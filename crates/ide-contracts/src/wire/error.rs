use std::fmt;

use serde::{Deserialize, Serialize};

/// Why a contract call did not produce a result. Shared by every contract so
/// that callers handle cancellation, staleness and refusal the same way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[non_exhaustive]
pub enum ContractError {
    Cancelled,
    TimedOut,
    /// Not allowed. `needs` says what would allow it (a permission, trust,
    /// an approval), when something would.
    Denied {
        reason: String,
        needs: Option<String>,
    },
    /// Computed for an older revision, epoch or generation.
    Stale,
    Unsupported,
    /// A bound was reached (`what` names it).
    Limit {
        what: String,
    },
    /// Malformed input: an identifier, a version, a path, a proposal.
    Invalid {
        what: String,
        reason: String,
    },
    Unavailable {
        reason: String,
    },
    /// The workspace host for this target is not connected. Local state is
    /// kept.
    Disconnected,
    /// The connection was lost while the operation ran. Not replayed
    /// automatically.
    Interrupted,
    Failed {
        reason: String,
    },
    /// A provider registration names a contract or version this build does
    /// not implement (PF-011).
    Version {
        provider: String,
        contract: String,
        offered: super::ContractVersion,
        implemented: super::ContractVersion,
    },
}

impl ContractError {
    pub fn invalid(what: &str, reason: impl Into<String>) -> Self {
        Self::Invalid {
            what: what.to_owned(),
            reason: reason.into(),
        }
    }

    pub fn limit(what: &str) -> Self {
        Self::Limit {
            what: what.to_owned(),
        }
    }
}

impl fmt::Display for ContractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("cancelled"),
            Self::TimedOut => f.write_str("timed out"),
            Self::Denied {
                reason,
                needs: Some(needs),
            } => write!(f, "not allowed: {reason} (needs {needs})"),
            Self::Denied {
                reason,
                needs: None,
            } => write!(f, "not allowed: {reason}"),
            Self::Stale => f.write_str("the result is out of date"),
            Self::Unsupported => f.write_str("not supported"),
            Self::Limit { what } => write!(f, "limit reached: {what}"),
            Self::Invalid { what, reason } => write!(f, "invalid {what}: {reason}"),
            Self::Unavailable { reason } => write!(f, "unavailable: {reason}"),
            Self::Disconnected => f.write_str("the workspace host is not connected"),
            Self::Interrupted => f.write_str("the connection was lost while the operation ran"),
            Self::Failed { reason } => f.write_str(reason),
            Self::Version {
                provider,
                contract,
                offered,
                implemented,
            } => write!(
                f,
                "{provider} needs {contract} version {offered}; this build implements version {implemented}"
            ),
        }
    }
}

impl std::error::Error for ContractError {}
