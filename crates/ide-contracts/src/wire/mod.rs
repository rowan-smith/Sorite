//! Serialisable contract data. Nothing here holds a [`crate::runtime`]
//! object: every type derives `Serialize`, which runtime objects do not
//! implement, so the compiler enforces the separation.

mod access;
mod agent;
mod analysis_host;
mod capability;
mod error;
mod evidence;
mod facts;
mod icon;
mod id;
mod invalidation;
mod proposal;
mod query_facts;
mod resource;
mod service;
mod version;

pub use access::{
    AccessClass, Budget, CallerRecord, CancelRequest, Privilege, Scope, Sensitivity, TimeBudget,
};
pub use agent::{
    AgentSessionId, CharterBudgets, CharterRequest, MAX_CHARTER_EXPIRY, MAX_CHARTER_ID,
    MAX_CHARTER_ITEMS, MAX_CHARTER_PURPOSE, OperationClass,
};
pub use analysis_host::{
    ANALYSIS_HOST_CONTRACT, ANALYSIS_HOST_VERSION, FactQuery, HostReply, HostRequest,
    MAX_HOST_FACTS, MAX_HOST_IN_FLIGHT, MAX_HOST_MESSAGE_BYTES, decode_host_message,
    encode_host_message,
};
pub use capability::{
    CapabilityDescriptor, ContextRole, CostHints, MAX_CAPABILITY_ID, valid_capability_id,
};
pub use error::ContractError;
pub use evidence::{
    Citation, Comparison, EvidenceId, EvidenceKind, EvidenceRecord, Hypothesis, MAX_CITATIONS,
    MAX_CLAIMS, MAX_EVIDENCE_TEXT, Observed, Predicted, Support,
};
pub use facts::{
    Confidence, Fact, FactLocation, FactSource, FactTarget, Freshness, Generations, IdentityScope,
    IntelligenceState, MAX_PROVIDER_ID, MAX_SYMBOL_ID, Provenance, ProviderTiers, Relation,
    SymbolId, Tier,
};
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
pub use query_facts::{
    QueryEvidence, QueryExecution, QueryFact, QueryFlow, QueryForm, QueryOutcome, QuerySource,
    QueryStep,
};
pub use resource::{
    AppFileKind, DocumentId, ExecutionTarget, LooseFileId, Place, RelPath, ResourceId, RootId,
};
pub use service::{
    ActionNeeds, ActionPlacement, Cell, ChildrenPage, ChildrenRequest, ConnectionFieldKind, Detail,
    DetailField, DetailSection, ENDPOINT_PLACE, LineLevel, MAX_ACTION_CHANGES, MAX_ACTION_FIELDS,
    MAX_ACTION_NODES, MAX_CHANGED_NODES, MAX_COMMAND_ARGS, MAX_COMMAND_BYTES,
    MAX_CONNECTION_FIELDS, MAX_DETAIL_BYTES, MAX_DETAIL_ROWS, MAX_DETAIL_SECTIONS, MAX_FILTER_TEXT,
    MAX_KIND_ENTRIES, MAX_METRICS, MAX_NODE_ID, MAX_PLAN, MAX_RUN_FIELDS, MAX_RUN_VALUE,
    MAX_SERVICE_CELLS, MAX_SERVICE_CURSOR, MAX_SERVICE_PAGE, MAX_SERVICE_TEXT, MAX_SIGN_INS,
    MetricUnit, NodeId, OperationEnd, ProgramCall, ResourceNode, RunFieldKind, RunPlan, RunRequest,
    SERVICES_CONTRACT, SERVICES_VERSION, SETTINGS_PLACE, Sample, ServiceAction, ServiceChange,
    ServiceClass, ServiceCommand, ServiceConnectionField, ServiceConnectionId,
    ServiceConnectionKind, ServiceFacet, ServiceFacetValue, ServiceFileKind, ServiceFilter,
    ServiceKindDescriptor, ServiceMetric, ServiceProgram, ServiceResourceKind, ServiceRunField,
    ServiceRunType, ServiceSignIns, ServiceStream, ServiceTool, Status, TerminalPlan, Tone,
    bound_nodes, check_fields, invisible, reorders_text, service_line, valid_service_local_id,
};
pub use version::{ContractVersion, Origin, ProviderHeader, VersionRange};
