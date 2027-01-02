//! Provider-neutral version control.
//!
//! The shared layer owns the parts every version control system needs:
//! the provider contract with capability negotiation ([`provider`]), the
//! repository registry that decides which repository owns each path across
//! providers ([`registry`]), the common status model ([`model`]) and the
//! ignore rules interface consumed by the exclusion service, and the diff
//! infrastructure ([`diff`]) that turns provider content into hunks. Providers plug
//! in behind [`VcsProvider`]; Git (the `ide-vcs-git` extension crate) is the
//! first. Git concepts
//! (index, HEAD, refs, submodules, worktrees) stay inside the Git provider
//! and reach consumers only as provider-defined labels and capabilities.
//!
//! Read-only work never runs code a repository controls (hooks, filters,
//! external diff or text conversion, credential or remote helpers, signing
//! or monitor commands): see `docs/architecture/version-control.md`.
//!
//! UI-free and independent of `ide-core`; the core owns activation,
//! refresh, caching and cancellation for every provider.

pub mod diff;
pub mod history;
pub mod merge;
pub mod model;
pub mod operation;
pub mod provider;
pub mod registry;

pub use history::{
    AnnotateTarget, AnnotatedRevision, Annotation, ChangeCountQuery, ChangeCounts, GraphRow,
    HistoryFilter, HistoryPage, HistoryQuery, HistoryScope, RevisionChange, RevisionDetail,
    RevisionInfo, RevisionRef,
};
pub use merge::{ConflictInfo, ConflictSide, Role};
pub use model::{
    CONTRACT_ID, CONTRACT_VERSION, Capability, Change, ChangeAction, ChangeRequest, Comparison,
    FileStatus, IgnoreExplanation, IgnoreProposal, IgnoreStatus, Label, Offer, PartialChange,
    Repository, Side, StatusReport, VcsError,
};
pub use operation::{
    Choice, Consent, Impact, OperationContext, OperationOutcome, OperationPlan, OperationRequest,
    OperationSpec, Param, ParamKind, Target,
};
pub use provider::{Cancel, IgnoreRules, StatusContext, VcsProvider};
pub use registry::{Discovery, Limits, Refusal, Registry};
