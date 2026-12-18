//! Serialisable contract data. Nothing here holds a [`crate::runtime`]
//! object: every type derives `Serialize`, which runtime objects do not
//! implement, so the compiler enforces the separation.

mod access;
mod agent;
mod capability;
mod error;
mod icon;
mod id;
mod invalidation;
mod proposal;
mod resource;
mod version;

pub use access::{
    AccessClass, Budget, CallerRecord, CancelRequest, Privilege, Scope, Sensitivity, TimeBudget,
};
pub use agent::{
    AgentSessionId, CharterBudgets, CharterRequest, MAX_CHARTER_EXPIRY, MAX_CHARTER_ID,
    MAX_CHARTER_ITEMS, MAX_CHARTER_PURPOSE, OperationClass,
};
pub use capability::{
    CapabilityDescriptor, ContextRole, CostHints, MAX_CAPABILITY_ID, valid_capability_id,
};
pub use error::ContractError;
pub(crate) use icon::check_badge;
pub use icon::{IconTone, LanguageIcon, MAX_ICON_BADGE_BYTES, MAX_ICON_BADGE_CHARS};
pub use id::{ContractId, ExtensionId, QualifiedId, TargetId};
pub use invalidation::{
    INVALIDATION_VERSION, Invalidation, MAX_CHANNEL_ID, MAX_SETTING_KEYS, RegistryKind,
};
pub use proposal::{
    Change, Expect, FileVersion, MAX_CHANGES, MAX_EDITS, Position, Proposal, TextEdit, TextTarget,
    WorkspacePath,
};
pub use resource::{
    AppFileKind, DocumentId, ExecutionTarget, LooseFileId, Place, RelPath, ResourceId, RootId,
};
pub use version::{ContractVersion, Origin, ProviderHeader, VersionRange};
