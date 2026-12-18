//! What a registered capability says about itself (ADR 0051, PF-009).
//!
//! A capability is one way to ask the core a question: a query any caller
//! with access may make, optionally offered to models as a tool, or used as
//! a context source. The descriptor is plain data so that it can be listed
//! to a frontend, an agent or an adapter; the handler that answers stays
//! with the host that registered it.

use serde::{Deserialize, Serialize};

use super::{AccessClass, Budget, ContractId, Origin};

/// Longest capability id, in bytes (`namespace.name`).
pub const MAX_CAPABILITY_ID: usize = 96;

/// Whether `id` is a capability id: two or more dot-separated parts of
/// lowercase ASCII letters, digits and `_`, the first a letter.
pub fn valid_capability_id(id: &str) -> bool {
    id.len() <= MAX_CAPABILITY_ID
        && id.contains('.')
        && id.split('.').all(|part| {
            part.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

/// Hints about what a call costs, for schedulers and budgets. Hints only:
/// limits are enforced from [`CapabilityDescriptor::limits`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CostHints {
    /// The call may wait on a service (a language server, a disk scan, a
    /// task) and answers later.
    pub may_block: bool,
    /// Typical size of a result, in bytes.
    pub expected_bytes: u64,
}

/// How an entry takes part in context collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextRole {
    /// Lower is asked first; ties keep the order of the request.
    pub priority: u8,
}

/// One registered capability.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityDescriptor {
    /// `namespace.name` (see [`valid_capability_id`]).
    pub id: String,
    pub version: u32,
    /// The contract the entry is registered under.
    pub contract: ContractId,
    pub description: String,
    /// What the result contains (the output schema, in words).
    pub output: String,
    /// JSON Schema of the input, as shown to models and adapters.
    pub input_schema: serde_json::Value,
    /// Assigned by the host at registration, never by a call.
    pub class: AccessClass,
    pub cost: CostHints,
    /// Largest input and output, most items, and time per call.
    pub limits: Budget,
    pub origin: Origin,
    /// Offered to models as a tool.
    pub tool: bool,
    /// A context source, when set.
    pub context: Option<ContextRole>,
}

impl CapabilityDescriptor {
    /// `id@version`.
    pub fn qualified(&self) -> String {
        format!("{}@{}", self.id, self.version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert!(valid_capability_id("sorite.read_range"));
        assert!(valid_capability_id("sorite.context.file"));
        for bad in [
            "",
            "read_range",
            "Sorite.read",
            "sorite.",
            ".x",
            "a.b-c",
            "a.1b",
        ] {
            assert!(!valid_capability_id(bad), "{bad}");
        }
        assert!(!valid_capability_id(&format!("a.{}", "b".repeat(100))));
    }
}
