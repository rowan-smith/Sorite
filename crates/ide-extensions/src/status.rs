//! The one display status of an extension, derived from its resolution
//! state and lifecycle (ADR 0070). Nothing new is stored.

use crate::lifecycle::Lifecycle;
use crate::{ExtensionRecord, ExtensionState};

/// What the Extensions view shows. "Installed" and "enabled" are filters
/// over these, not statuses: every record is installed; enabled means
/// inactive or active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Status {
    Active,
    Inactive,
    AwaitingPermissions,
    Failed,
    Incompatible,
    Disabled,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Active => "Active",
            Self::Inactive => "Inactive",
            Self::AwaitingPermissions => "Awaiting permissions",
            Self::Failed => "Failed",
            Self::Incompatible => "Incompatible",
            Self::Disabled => "Disabled",
        }
    }

    /// Resolved and listed (inactive or active).
    pub fn is_enabled(self) -> bool {
        matches!(self, Self::Active | Self::Inactive)
    }
}

/// A record's status, with the reason when there is one, and whether it is
/// in a transition (activating or deactivating, shown as Active).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayStatus {
    pub status: Status,
    pub reason: Option<String>,
    pub transient: bool,
}

impl ExtensionRecord {
    pub fn status(&self) -> DisplayStatus {
        let plain = |status| DisplayStatus {
            status,
            reason: None,
            transient: false,
        };
        let failed = |reason: &str| DisplayStatus {
            status: Status::Failed,
            reason: Some(reason.to_owned()),
            transient: false,
        };
        match &self.state {
            // EM-008: Disabled only once its owned work ended; until then
            // it is shown stopping (transient), or failed with why.
            ExtensionState::Disabled => match &self.teardown {
                None => plain(Status::Disabled),
                Some(t) if t.failed => DisplayStatus {
                    status: Status::Failed,
                    reason: Some(format!("disable failed: {}", t.reason)),
                    transient: false,
                },
                Some(t) => DisplayStatus {
                    status: Status::Disabled,
                    reason: Some(format!("stopping: {}", t.reason)),
                    transient: true,
                },
            },
            ExtensionState::Incompatible(reason) => DisplayStatus {
                status: Status::Incompatible,
                reason: Some(reason.clone()),
                transient: false,
            },
            ExtensionState::Invalid(reason)
            | ExtensionState::Conflict(reason)
            | ExtensionState::MissingDependency(reason) => failed(reason),
            ExtensionState::NeedsConsent(names) => DisplayStatus {
                status: Status::AwaitingPermissions,
                reason: Some(format!("asks for {}", names.join(", "))),
                transient: false,
            },
            ExtensionState::Enabled => match self.lifecycle {
                Lifecycle::Active => plain(Status::Active),
                Lifecycle::Activating | Lifecycle::Deactivating => DisplayStatus {
                    status: Status::Active,
                    reason: None,
                    transient: true,
                },
                Lifecycle::Failed => failed("its activation failed"),
                Lifecycle::Installed
                | Lifecycle::Resolved
                | Lifecycle::Inactive
                | Lifecycle::Disabled => plain(Status::Inactive),
            },
        }
    }
}
