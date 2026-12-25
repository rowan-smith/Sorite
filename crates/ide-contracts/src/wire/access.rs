use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{ExtensionId, RootId};

/// What kind of data a query exposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Sensitivity {
    /// Names and structure: file lists, project graph, symbol names.
    Structure,
    /// Source text and diagnostics.
    Content,
    /// Version control history and author data.
    History,
    /// Terminal and task output, environment variable names.
    Runtime,
    /// Paused program state.
    Debugger,
}

/// An action that needs explicit approval every time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Privilege {
    Process,
    Network,
    UnreviewedWrite,
    DebuggerControl,
    Secret,
    /// Use a service through one connection. Held by the connection, not
    /// by a folder (ADR 0068).
    Service(super::ServiceClass),
}

/// How much a call may do, checked in one place by the core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "detail", rename_all = "camelCase")]
#[non_exhaustive]
pub enum AccessClass {
    /// Observe coarse invalidations.
    Event,
    Query(Sensitivity),
    /// Run a registered command.
    Command,
    /// Propose a change for review.
    Proposal,
    Privileged(Privilege),
}

/// What a call is authorised for: one workspace root at one epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Scope {
    pub root: RootId,
    pub epoch: u64,
}

/// Bounds on one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Budget {
    pub max_input_bytes: u64,
    pub max_output_bytes: u64,
    pub max_items: u32,
    pub time: TimeBudget,
}

/// The wire form of a deadline: a duration from when the receiver gets the
/// request. Converted to a [`crate::Deadline`] at each process boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TimeBudget {
    pub millis: u32,
}

impl TimeBudget {
    /// Saturates at `u32::MAX` milliseconds (about 49 days).
    pub fn from_duration(duration: Duration) -> Self {
        Self {
            millis: u32::try_from(duration.as_millis()).unwrap_or(u32::MAX),
        }
    }

    pub fn duration(self) -> Duration {
        Duration::from_millis(u64::from(self.millis))
    }
}

/// The wire form of cancellation: names the ticket of a running request.
/// The receiving host cancels the [`crate::CancelToken`] it keeps for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CancelRequest {
    pub ticket: u64,
}

/// Who a proposal or record came from, for people to read (review, audit,
/// history). Data only: deserialising one grants nothing. Authority comes
/// from the process-local [`crate::Caller`], which the host sets.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[non_exhaustive]
pub enum CallerRecord {
    User,
    FirstParty {
        feature: String,
    },
    Extension {
        id: ExtensionId,
    },
    Agent {
        run: u64,
        provider: String,
        model: String,
    },
}
