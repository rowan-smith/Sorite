//! The debugger for the workbench: what can be debugged, the session's
//! state (stop, call stack, scopes, watches, console), variables fetched
//! only when opened, and the prediction of the next steps. Everything is
//! the core's: it checks trust, speaks to the adapter, keeps the bounds and
//! the generation of each stop (references are valid for one stop only).
//! `debugChanged` (coalesced) follows any change; the page pulls.

use std::collections::BTreeSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use ide_core::ProjectsState;
use ide_core::debug::{Children, SessionState, SourceMatch, WatchResult};
use ide_core::languages::LanguageId;
use ide_core::languages::predict::{PredictEnd, PredictKind, PredictResult};
use ide_core::prediction::PredictionView;
use ide_core::tasks::RunId;
use serde::{Deserialize, Serialize};

use crate::diagnostics::bounded;
use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

/// Console lines sent (the newest).
pub const MAX_CONSOLE: usize = 500;
/// Longest watch expression accepted.
pub const MAX_EXPRESSION: usize = 1024;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum WireDebugTarget {
    /// A source program of a project (a Python file), workspace-relative.
    Program { project: String, path: String },
    /// An executable a build run reported.
    Artifact { run: String, target: String },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireTargetOption {
    pub target: WireDebugTarget,
    pub label: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireSessionState {
    Launching,
    Initializing,
    Configuring,
    Running,
    Stopped,
    Terminating,
    Ended,
    Failed { message: String },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireFrame {
    pub id: String,
    pub name: String,
    /// `file:line`, or the source name, or "no source".
    pub place: String,
    pub selected: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireScope {
    pub name: String,
    pub reference: String,
    /// Fetching it may be slow; never fetched automatically.
    pub expensive: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireWatchResult {
    NotEvaluated,
    Pending,
    Value {
        value: String,
        type_name: Option<String>,
    },
    Error {
        message: String,
    },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireWatch {
    pub id: String,
    pub expression: String,
    pub result: WireWatchResult,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireConsoleLine {
    pub category: String,
    pub text: String,
}

/// Where the program is paused (the selected frame).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WirePosition {
    /// Workspace-relative (a file outside the folder is shown by name).
    pub path: String,
    /// The open document showing it, if any.
    pub doc: Option<String>,
    /// One-based.
    pub line: u32,
    /// Why the source shown may not be the code that runs.
    pub source_changed: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireSession {
    /// Changes with every session.
    pub id: String,
    pub label: String,
    pub state: WireSessionState,
    pub live: bool,
    /// Moves with every stop: variable references belong to one stop.
    pub suspend: String,
    /// "breakpoint", "step", ... with the adapter's text.
    pub stop: Option<String>,
    pub exception: Option<String>,
    pub exit_code: Option<i64>,
    pub position: Option<WirePosition>,
    pub frames: Vec<WireFrame>,
    pub more_frames: bool,
    pub scopes: Vec<WireScope>,
    pub watches: Vec<WireWatch>,
    pub console: Vec<WireConsoleLine>,
    /// Lines not kept (the core's console bound) or not sent.
    pub console_dropped: u64,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum WireNoteKind {
    Value,
    Failure,
    Unknown,
}

/// A note at the end of a line; each says "predicted" or "prediction
/// stops", so the meaning never rests on colour.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireNote {
    pub line: u32,
    pub text: String,
    pub kind: WireNoteKind,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WirePrediction {
    Hidden,
    Off,
    Waiting,
    Unavailable {
        reason: String,
    },
    Ready {
        path: String,
        doc: Option<String>,
        /// One line for the panel.
        status: String,
        /// Evidence and assumptions.
        explanation: String,
        notes: Vec<WireNote>,
        /// Lines that will not run (one-based, inclusive).
        unreachable: Vec<(u32, u32)>,
        next_line: Option<u32>,
        failure_line: Option<u32>,
    },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WirePredictionSettings {
    pub enabled: bool,
    /// The paused file's language: its effective setting, and whether it
    /// overrides the global one.
    pub language: Option<WireLanguageSetting>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireLanguageSetting {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub overridden: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct DebugStateReply {
    pub session: Option<WireSession>,
    pub prediction: WirePrediction,
    pub settings: WirePredictionSettings,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireVariable {
    pub name: String,
    pub value: String,
    pub type_name: Option<String>,
    /// Non-empty: it can be opened.
    pub reference: Option<String>,
    /// Opening it runs code (a getter).
    pub lazy: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChildrenReply {
    /// Not opened in this stop.
    Closed,
    Loading,
    Loaded {
        items: Vec<WireVariable>,
        truncated: bool,
    },
    Failed {
        message: String,
    },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireDebugAction {
    Continue,
    Pause,
    StepOver,
    StepIn,
    StepOut,
    Stop,
    MoreFrames,
}

fn parse_i64(value: &str, what: &str) -> Result<i64, BridgeError> {
    if value.len() > 21 {
        return Err(BridgeError::invalid(what));
    }
    value.parse().map_err(|_| BridgeError::invalid(what))
}

fn refused(message: String) -> BridgeError {
    BridgeError::Refused(bounded(&message))
}

fn state_of(s: &SessionState) -> WireSessionState {
    match s {
        SessionState::Launching => WireSessionState::Launching,
        SessionState::Initializing => WireSessionState::Initializing,
        SessionState::Configuring => WireSessionState::Configuring,
        SessionState::Running => WireSessionState::Running,
        SessionState::Stopped => WireSessionState::Stopped,
        SessionState::Terminating => WireSessionState::Terminating,
        SessionState::Ended => WireSessionState::Ended,
        SessionState::Failed(m) => WireSessionState::Failed {
            message: bounded(m),
        },
    }
}

/// Notes by line, as the egui editor shows them.
pub fn prediction_notes(result: &PredictResult) -> Vec<WireNote> {
    result
        .items
        .iter()
        .filter_map(|item| {
            let (text, kind) = match &item.kind {
                PredictKind::Assigned { name, value } => {
                    (format!("predicted: {name} = {value}"), WireNoteKind::Value)
                }
                PredictKind::Condition(b) => {
                    (format!("predicted: condition {b}"), WireNoteKind::Value)
                }
                PredictKind::Returns(Some(value)) => {
                    (format!("predicted return: {value}"), WireNoteKind::Value)
                }
                PredictKind::Returns(None) => ("predicted return".into(), WireNoteKind::Value),
                PredictKind::Failure(message) => (
                    format!("predicted failure: {message}"),
                    WireNoteKind::Failure,
                ),
                PredictKind::Unknown(reason) => {
                    (format!("prediction stops: {reason}"), WireNoteKind::Unknown)
                }
                PredictKind::Unreachable { .. } => return None,
            };
            Some(WireNote {
                line: item.line,
                text: bounded(&text),
                kind,
            })
        })
        .collect()
}

pub fn prediction_status(result: &PredictResult) -> String {
    let next = result
        .next_line()
        .map(|l| format!("next line {l}; "))
        .unwrap_or_default();
    let end = match &result.end {
        PredictEnd::Returns {
            line,
            value: Some(v),
        } => format!("predicted return {v} at line {line}"),
        PredictEnd::Returns { line, value: None } => format!("predicted return at line {line}"),
        PredictEnd::Fails { line, message } => {
            format!("predicted failure at line {line}: {message}")
        }
        PredictEnd::Unknown { line, reason } => {
            format!("prediction stops at line {line}: {reason}")
        }
        PredictEnd::EndOfCode { line } => format!("runs to the end (line {line})"),
        PredictEnd::Limit(why) => format!("prediction stopped: {why}"),
    };
    bounded(&format!("Prediction: {next}{end}."))
}

fn prediction_explanation(result: &PredictResult) -> String {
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
    bounded(&text)
}

impl Owner {
    fn doc_for(&self, path: &std::path::Path) -> Option<String> {
        self.ide
            .documents()
            .find(|d| d.path == path)
            .map(|d| d.id.as_u64().to_string())
    }

    /// What can be debugged now: the active Python file of a discovered
    /// project, and executables of finished builds (as in the egui app).
    pub fn debug_targets(&self, doc: Option<&str>) -> Result<Vec<WireTargetOption>, BridgeError> {
        let mut targets = Vec::new();
        let file = match doc {
            Some(doc) => {
                let id = self.document_id(doc)?;
                Some(self.ide.document(id).expect("exists").path.clone())
            }
            None => None,
        };
        if let (Some(path), ProjectsState::Ready(report)) = (file, self.ide.projects())
            && let Some(project) = report
                .projects
                .iter()
                .filter(|p| path.starts_with(&p.root) && p.language.as_str() == "python")
                .max_by_key(|p| p.root.components().count())
        {
            targets.push(WireTargetOption {
                label: path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                target: WireDebugTarget::Program {
                    project: project.id.clone(),
                    path: self.wire_path(&path),
                },
            });
        }
        let mut seen = BTreeSet::new();
        for run in self.ide.task_runs().iter().rev() {
            for artifact in run.artifacts.iter().filter(|a| !a.test) {
                if seen.insert(artifact.target.clone()) {
                    targets.push(WireTargetOption {
                        label: format!("{} (build run {})", artifact.target, run.id.0),
                        target: WireDebugTarget::Artifact {
                            run: run.id.0.to_string(),
                            target: artifact.target.clone(),
                        },
                    });
                }
            }
        }
        Ok(targets)
    }

    /// Start debugging a target from [`Owner::debug_targets`]. The core
    /// checks trust and builds the launch plan from the provider.
    pub fn debug_start(&mut self, target: &WireDebugTarget) -> Result<String, BridgeError> {
        let id = match target {
            WireDebugTarget::Program { project, path } => {
                let path = self.workspace_path(path)?;
                match self.ide.projects() {
                    ProjectsState::Ready(r) if r.projects.iter().any(|p| &p.id == project) => {}
                    _ => return Err(BridgeError::NotFound("project".into())),
                }
                self.ide.debug_program(project, &path)
            }
            WireDebugTarget::Artifact { run, target } => {
                let run = RunId(
                    u64::try_from(parse_i64(run, "run id")?)
                        .map_err(|_| BridgeError::invalid("run id"))?,
                );
                let known = self
                    .ide
                    .task_run(run)
                    .is_some_and(|r| r.artifacts.iter().any(|a| &a.target == target && !a.test));
                if !known {
                    return Err(BridgeError::NotFound("build output".into()));
                }
                self.ide.debug_artifact(run, target)
            }
        };
        id.map(|i| i.to_string()).map_err(refused)
    }

    pub fn debug_action(&mut self, action: WireDebugAction) -> Result<(), BridgeError> {
        let result = match action {
            WireDebugAction::Continue => self.ide.debug_continue(),
            WireDebugAction::Pause => self.ide.debug_pause(),
            WireDebugAction::StepOver => self.ide.debug_step_over(),
            WireDebugAction::StepIn => self.ide.debug_step_in(),
            WireDebugAction::StepOut => self.ide.debug_step_out(),
            WireDebugAction::MoreFrames => self.ide.debug_load_more_frames(),
            WireDebugAction::Stop => {
                self.ide.debug_stop();
                Ok(())
            }
        };
        result.map_err(refused)
    }

    pub fn debug_select_frame(&mut self, frame: &str) -> Result<(), BridgeError> {
        let frame = parse_i64(frame, "frame")?;
        let events = self.ide.debug_select_frame(frame).map_err(refused)?;
        self.handle_ide_events(events);
        Ok(())
    }

    /// Open a scope or value (fetched now; `debugChanged` follows).
    pub fn debug_expand(&mut self, reference: &str) -> Result<(), BridgeError> {
        let reference = parse_i64(reference, "reference")?;
        self.ide.debug_expand(reference).map_err(refused)
    }

    pub fn debug_collapse(&mut self, reference: &str) -> Result<(), BridgeError> {
        self.ide.debug_collapse(parse_i64(reference, "reference")?);
        Ok(())
    }

    pub fn debug_children(&self, reference: &str) -> Result<ChildrenReply, BridgeError> {
        let reference = parse_i64(reference, "reference")?;
        let session = self
            .ide
            .debug_session()
            .ok_or_else(|| BridgeError::NotFound("debug session".into()))?;
        Ok(match session.children(reference) {
            None => ChildrenReply::Closed,
            Some(Children::Loading) => ChildrenReply::Loading,
            Some(Children::Failed(m)) => ChildrenReply::Failed {
                message: bounded(m),
            },
            Some(Children::Loaded { items, truncated }) => ChildrenReply::Loaded {
                items: items
                    .iter()
                    .map(|v| WireVariable {
                        name: bounded(&v.name),
                        value: bounded(&v.value),
                        type_name: v.type_name.as_deref().map(bounded),
                        reference: (v.reference > 0).then(|| v.reference.to_string()),
                        lazy: v.lazy,
                    })
                    .collect(),
                truncated: *truncated,
            },
        })
    }

    pub fn debug_add_watch(&mut self, expression: &str) -> Result<String, BridgeError> {
        if expression.trim().is_empty() || expression.len() > MAX_EXPRESSION {
            return Err(BridgeError::invalid("expression"));
        }
        self.ide
            .debug_add_watch(expression.trim())
            .map(|id| id.to_string())
            .map_err(refused)
    }

    /// Evaluate a watch now; it may run the program's code.
    pub fn debug_evaluate_watch(&mut self, id: &str) -> Result<(), BridgeError> {
        let id =
            u64::try_from(parse_i64(id, "watch")?).map_err(|_| BridgeError::invalid("watch"))?;
        self.ide.debug_evaluate_watch(id).map_err(refused)
    }

    pub fn debug_remove_watch(&mut self, id: &str) -> Result<(), BridgeError> {
        let id =
            u64::try_from(parse_i64(id, "watch")?).map_err(|_| BridgeError::invalid("watch"))?;
        self.ide.debug_remove_watch(id);
        Ok(())
    }

    /// Prediction on or off everywhere, or for one language (`None`
    /// follows the global setting).
    pub fn set_prediction(
        &mut self,
        enabled: bool,
        language: Option<(String, Option<bool>)>,
    ) -> Result<(), BridgeError> {
        match language {
            None => self.ide.set_prediction_enabled(enabled),
            Some((id, value)) => {
                if id.len() > 64 || self.ide.languages().get(&LanguageId::new(&id)).is_none() {
                    return Err(BridgeError::invalid("language"));
                }
                self.ide
                    .set_prediction_for_language(&LanguageId::new(&id), value);
            }
        }
        Ok(())
    }

    pub fn debug_state(&self) -> DebugStateReply {
        let session = self.ide.debug_session().map(|s| {
            let position = self.ide.debug_position().map(|(path, line)| WirePosition {
                path: self.wire_path(path),
                doc: self.doc_for(path),
                line,
                source_changed: match self.ide.debug_source_match(path) {
                    SourceMatch::Changed(why) => Some(bounded(&why)),
                    _ => None,
                },
            });
            let lines: Vec<_> = s.console().collect();
            let skip = lines.len().saturating_sub(MAX_CONSOLE);
            WireSession {
                id: self
                    .ide
                    .debug_label()
                    .map(|(id, _)| id.to_string())
                    .unwrap_or_default(),
                label: self
                    .ide
                    .debug_label()
                    .map(|(_, l)| l.to_owned())
                    .unwrap_or_default(),
                state: state_of(s.state()),
                live: s.state().is_live(),
                suspend: s.suspend_generation().to_string(),
                stop: s.stop_info().map(|stop| {
                    let mut text = stop.reason.clone();
                    if let Some(t) = stop.text.as_ref().or(stop.description.as_ref()) {
                        text.push_str(": ");
                        text.push_str(t);
                    }
                    bounded(&text)
                }),
                exception: s.exception().map(|e| {
                    bounded(&format!(
                        "{}: {}",
                        e.id,
                        e.description.as_deref().unwrap_or("")
                    ))
                }),
                exit_code: s.exit_code(),
                position,
                frames: s
                    .frames()
                    .iter()
                    .map(|f| WireFrame {
                        id: f.id.to_string(),
                        name: bounded(&f.name),
                        place: match (&f.path, &f.source_name) {
                            (Some(path), _) => format!(
                                "{}:{}",
                                path.file_name().unwrap_or_default().to_string_lossy(),
                                f.line
                            ),
                            (None, Some(name)) => format!("{}:{}", bounded(name), f.line),
                            (None, None) => "no source".into(),
                        },
                        selected: s.selected_frame() == Some(f.id),
                    })
                    .collect(),
                more_frames: s.more_frames(),
                scopes: s
                    .scopes()
                    .iter()
                    .map(|sc| WireScope {
                        name: bounded(&sc.name),
                        reference: sc.reference.to_string(),
                        expensive: sc.expensive,
                    })
                    .collect(),
                watches: s
                    .watches()
                    .iter()
                    .map(|w| WireWatch {
                        id: w.id.to_string(),
                        expression: w.expression.clone(),
                        result: match &w.result {
                            WatchResult::NotEvaluated => WireWatchResult::NotEvaluated,
                            WatchResult::Pending => WireWatchResult::Pending,
                            WatchResult::Value {
                                value, type_name, ..
                            } => WireWatchResult::Value {
                                value: bounded(value),
                                type_name: type_name.clone(),
                            },
                            WatchResult::Error(e) => WireWatchResult::Error {
                                message: bounded(e),
                            },
                        },
                    })
                    .collect(),
                console: lines[skip..]
                    .iter()
                    .map(|l| WireConsoleLine {
                        category: l.category.clone(),
                        text: bounded(&l.text),
                    })
                    .collect(),
                console_dropped: s.console_dropped() + skip as u64,
            }
        });
        let prediction = match self.ide.prediction() {
            PredictionView::Hidden => WirePrediction::Hidden,
            PredictionView::Off => WirePrediction::Off,
            PredictionView::Waiting => WirePrediction::Waiting,
            PredictionView::Unavailable(why) => WirePrediction::Unavailable {
                reason: bounded(why),
            },
            PredictionView::Ready { path, result } => WirePrediction::Ready {
                path: self.wire_path(path),
                doc: self.doc_for(path),
                status: prediction_status(result),
                explanation: prediction_explanation(result),
                notes: prediction_notes(result),
                unreachable: result
                    .items
                    .iter()
                    .filter_map(|i| match i.kind {
                        PredictKind::Unreachable { last_line } => Some((i.line, last_line)),
                        _ => None,
                    })
                    .collect(),
                next_line: result.next_line(),
                failure_line: match &result.end {
                    PredictEnd::Fails { line, .. } => Some(*line),
                    _ => None,
                },
            },
        };
        let settings = self.ide.prediction_settings();
        let language = self.ide.debug_position().map(|(path, _)| {
            let language = self.ide.languages().detect(path);
            let overridden = settings.languages.get(language.id.as_str()).copied();
            WireLanguageSetting {
                id: language.id.as_str().to_owned(),
                name: language.name.clone(),
                enabled: overridden.unwrap_or(settings.enabled),
                overridden: overridden.is_some(),
            }
        });
        DebugStateReply {
            session,
            prediction,
            settings: WirePredictionSettings {
                enabled: settings.enabled,
                language,
            },
        }
    }

    /// What `debugChanged` follows: the state and every opened node.
    pub(crate) fn debug_fingerprint(&self) -> u64 {
        let mut h = DefaultHasher::new();
        let state = self.debug_state();
        state.hash(&mut h);
        if let Some(s) = self.ide.debug_session() {
            // Opened nodes change without changing the state above.
            // Walk every opened node from the scopes down (the core caps
            // how many are open).
            let mut stack: Vec<i64> = s.scopes().iter().map(|sc| sc.reference).collect();
            let mut seen = BTreeSet::new();
            while let Some(reference) = stack.pop() {
                if !seen.insert(reference) {
                    continue;
                }
                let children = s.children(reference);
                format!("{reference}:{children:?}").hash(&mut h);
                if let Some(Children::Loaded { items, .. }) = children {
                    stack.extend(items.iter().map(|v| v.reference).filter(|r| *r > 0));
                }
            }
            for f in s.frames() {
                f.id.hash(&mut h);
            }
            s.pending_requests().hash(&mut h);
        }
        // Targets come from build runs (their artifacts).
        for run in self.ide.task_runs() {
            run.artifacts.len().hash(&mut h);
        }
        h.finish()
    }

    pub(crate) fn report_debug_changes(&mut self) {
        let now = self.debug_fingerprint();
        if now != self.debug_seen {
            self.debug_seen = now;
            self.emit(Event::DebugChanged);
        }
    }
}
