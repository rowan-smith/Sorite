//! Agent session charters (ADR 0076, AG-003): what an agent may *ask* for.
//!
//! An agent submits a [`CharterRequest`]. Sorite renders it in its own
//! words, the person edits or declines it, and only the version the person
//! approves exists, inside the core. There is deliberately no wire type for
//! an approved charter: nothing an agent, a model or a protocol sends can
//! decode into one.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::RootId;

/// Most roots, configurations, tests or classes one request may name.
pub const MAX_CHARTER_ITEMS: usize = 16;
/// Longest identifier (configuration or test) a request may name.
pub const MAX_CHARTER_ID: usize = 256;
/// Longest stated purpose, in characters.
pub const MAX_CHARTER_PURPOSE: usize = 500;
/// Longest expiry a person may approve.
pub const MAX_CHARTER_EXPIRY: Duration = Duration::from_secs(4 * 60 * 60);

/// An agent session, for its lifetime. Assigned by the core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AgentSessionId(pub u64);

/// What an agent session may do, each opt-in in the charter (ADR 0077,
/// specification section 5). Evaluation, attach, memory reads and memory
/// modification have no class and so cannot be chartered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[non_exhaustive]
pub enum OperationClass {
    #[serde(rename = "debug.observe")]
    DebugObserve,
    #[serde(rename = "debug.observe.user")]
    DebugObserveUser,
    #[serde(rename = "debug.launch")]
    DebugLaunch,
    #[serde(rename = "debug.breakpoints")]
    DebugBreakpoints,
    #[serde(rename = "debug.execution")]
    DebugExecution,
    #[serde(rename = "debug.disassembly")]
    DebugDisassembly,
    #[serde(rename = "debug.terminate")]
    DebugTerminate,
    #[serde(rename = "prediction.compare")]
    PredictionCompare,
    #[serde(rename = "tests.run")]
    TestsRun,
    /// A bounded profile of an approved profile configuration the agent
    /// launches; stop its own captures (AG-014). Never an attach.
    #[serde(rename = "profile.capture")]
    ProfileCapture,
    /// Read-only inspection of an approved configuration's output and
    /// compiler listings through the listing providers (AG-014).
    #[serde(rename = "artifacts.inspect")]
    ArtifactsInspect,
    /// Send saved HTTP requests to loopback destinations, each bound by
    /// the person's approval to its destination, method, content and
    /// credentials (AG-017).
    #[serde(rename = "http.send")]
    HttpSend,
    /// Build the program of an approved run configuration, each build held
    /// to the plan the person approved (AG-020, ADR 0118). Test builds only.
    #[serde(rename = "build.run")]
    BuildRun,
}

impl OperationClass {
    pub const ALL: [OperationClass; 13] = [
        OperationClass::DebugObserve,
        OperationClass::DebugObserveUser,
        OperationClass::DebugLaunch,
        OperationClass::DebugBreakpoints,
        OperationClass::DebugExecution,
        OperationClass::DebugDisassembly,
        OperationClass::DebugTerminate,
        OperationClass::PredictionCompare,
        OperationClass::TestsRun,
        OperationClass::ProfileCapture,
        OperationClass::ArtifactsInspect,
        OperationClass::HttpSend,
        OperationClass::BuildRun,
    ];

    /// The stable identifier (`debug.observe`).
    pub fn id(self) -> &'static str {
        match self {
            OperationClass::DebugObserve => "debug.observe",
            OperationClass::DebugObserveUser => "debug.observe.user",
            OperationClass::DebugLaunch => "debug.launch",
            OperationClass::DebugBreakpoints => "debug.breakpoints",
            OperationClass::DebugExecution => "debug.execution",
            OperationClass::DebugDisassembly => "debug.disassembly",
            OperationClass::DebugTerminate => "debug.terminate",
            OperationClass::PredictionCompare => "prediction.compare",
            OperationClass::TestsRun => "tests.run",
            OperationClass::ProfileCapture => "profile.capture",
            OperationClass::ArtifactsInspect => "artifacts.inspect",
            OperationClass::HttpSend => "http.send",
            OperationClass::BuildRun => "build.run",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == id)
    }

    /// Whether operations of this class change state (launch, step,
    /// breakpoints, runs) rather than read it.
    pub fn changes_state(self) -> bool {
        !matches!(
            self,
            OperationClass::DebugObserve
                | OperationClass::DebugObserveUser
                | OperationClass::DebugDisassembly
                | OperationClass::PredictionCompare
        )
    }
}

/// IDE-side budgets of one agent session (specification section 4.4).
/// Model-side limits stay in the agent run's limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CharterBudgets {
    /// Hard end after this long (monotonic).
    pub expiry_minutes: u32,
    /// Every admitted call, queries included.
    pub operations: u32,
    /// Launch, step, continue, pause, breakpoint, run.
    pub state_changing: u32,
    /// Agent-owned temporary breakpoints at once.
    pub breakpoints: u32,
    /// Debug launches and test runs.
    pub launches: u32,
    /// Stops over the session (prevents step loops).
    pub stops: u32,
    /// Bytes of inspection output to the model over the session.
    pub output_bytes: u64,
    /// Bytes of inspection output in one call.
    pub output_bytes_per_call: u64,
}

impl Default for CharterBudgets {
    /// The provisional defaults the owner accepted (D9).
    fn default() -> Self {
        Self {
            expiry_minutes: 30,
            operations: 500,
            state_changing: 200,
            breakpoints: 16,
            launches: 10,
            stops: 100,
            output_bytes: 4 * 1024 * 1024,
            output_bytes_per_call: 64 * 1024,
        }
    }
}

impl CharterBudgets {
    /// The largest values a person may approve.
    pub const MAX: CharterBudgets = CharterBudgets {
        expiry_minutes: (MAX_CHARTER_EXPIRY.as_secs() / 60) as u32,
        operations: 2_000,
        state_changing: 1_000,
        breakpoints: 64,
        launches: 50,
        stops: 500,
        output_bytes: 16 * 1024 * 1024,
        output_bytes_per_call: 256 * 1024,
    };

    /// Each value held between 1 and [`Self::MAX`].
    pub fn clamped(self) -> Self {
        let m = Self::MAX;
        Self {
            expiry_minutes: self.expiry_minutes.clamp(1, m.expiry_minutes),
            operations: self.operations.clamp(1, m.operations),
            state_changing: self.state_changing.clamp(1, m.state_changing),
            breakpoints: self.breakpoints.clamp(1, m.breakpoints),
            launches: self.launches.clamp(1, m.launches),
            stops: self.stops.clamp(1, m.stops),
            output_bytes: self.output_bytes.clamp(1, m.output_bytes),
            output_bytes_per_call: self.output_bytes_per_call.clamp(1, m.output_bytes_per_call),
        }
    }

    pub fn expiry(&self) -> Duration {
        Duration::from_secs(u64::from(self.expiry_minutes) * 60)
    }
}

/// What an agent asks for. Untrusted data: it grants nothing, and Sorite
/// shows it as a request, never as an approval.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CharterRequest {
    #[serde(default)]
    pub roots: Vec<RootId>,
    /// Run or debug configuration ids.
    #[serde(default)]
    pub configurations: Vec<String>,
    /// Test configuration ids or discovered test selectors within them.
    #[serde(default)]
    pub tests: Vec<String>,
    /// Class identifiers (`debug.observe`); unknown ones are shown and
    /// dropped.
    #[serde(default)]
    pub classes: Vec<String>,
    #[serde(default)]
    pub budgets: Option<CharterBudgets>,
    /// The agent's stated goal, shown framed as the agent's words.
    #[serde(default)]
    pub purpose: String,
}

impl CharterRequest {
    /// Refuse a request past the size limits instead of cutting it.
    pub fn check(&self) -> Result<(), String> {
        let lists = [
            ("roots", self.roots.len()),
            ("configurations", self.configurations.len()),
            ("tests", self.tests.len()),
            ("classes", self.classes.len()),
        ];
        for (what, n) in lists {
            if n > MAX_CHARTER_ITEMS {
                return Err(format!(
                    "a charter request names at most {MAX_CHARTER_ITEMS} {what}"
                ));
            }
        }
        let ids = self
            .configurations
            .iter()
            .chain(&self.tests)
            .chain(&self.classes);
        for id in ids {
            if id.is_empty() || id.len() > MAX_CHARTER_ID || id.chars().any(char::is_control) {
                return Err("a charter request names an invalid identifier".into());
            }
        }
        if self.purpose.chars().count() > MAX_CHARTER_PURPOSE {
            return Err(format!(
                "a charter request's purpose is at most {MAX_CHARTER_PURPOSE} characters"
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_round_trip_by_their_stable_ids() {
        for class in OperationClass::ALL {
            assert_eq!(OperationClass::parse(class.id()), Some(class));
            let json = serde_json::to_string(&class).unwrap();
            assert_eq!(json, format!("\"{}\"", class.id()));
        }
        assert_eq!(OperationClass::parse("debug.evaluate"), None);
        assert_eq!(OperationClass::parse("memory.write"), None);
    }

    #[test]
    fn requests_are_bounded_and_strict() {
        let mut request = CharterRequest {
            classes: vec!["debug.observe".into()],
            ..Default::default()
        };
        assert!(request.check().is_ok());
        request.classes = vec!["x".into(); MAX_CHARTER_ITEMS + 1];
        assert!(request.check().is_err());
        request.classes = vec!["a\u{7}".into()];
        assert!(request.check().is_err());
        request.classes.clear();
        request.purpose = "p".repeat(MAX_CHARTER_PURPOSE + 1);
        assert!(request.check().is_err());
        // Fields a request cannot carry: an approval, a generation, an id.
        for forged in [
            r#"{"approved": true}"#,
            r#"{"generation": 3}"#,
            r#"{"session": 1}"#,
            r#"{"fingerprint": 1}"#,
        ] {
            assert!(
                serde_json::from_str::<CharterRequest>(forged).is_err(),
                "{forged}"
            );
        }
    }

    #[test]
    fn budgets_clamp_to_the_approvable_range() {
        let huge = CharterBudgets {
            expiry_minutes: u32::MAX,
            operations: 0,
            ..CharterBudgets::default()
        }
        .clamped();
        assert_eq!(huge.expiry_minutes, CharterBudgets::MAX.expiry_minutes);
        assert_eq!(huge.operations, 1);
        assert_eq!(
            CharterBudgets::default().expiry(),
            Duration::from_secs(1800)
        );
    }
}
