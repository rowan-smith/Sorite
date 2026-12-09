use serde::{Deserialize, Serialize};

use super::{DocumentId, ExecutionTarget, RootId};

/// Something changed; consumers fetch it again. Closed, coarse and
/// content-free: an invalidation names what changed, never what it now
/// holds, so it is cheap to coalesce and safe to show any observer. New
/// variants come only with a contract version change.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[non_exhaustive]
pub enum Invalidation {
    Document {
        doc: DocumentId,
        revision: u64,
    },
    DocumentClosed {
        doc: DocumentId,
    },
    /// Diagnostics of one document, or of all when `doc` is `None`.
    Diagnostics {
        doc: Option<DocumentId>,
    },
    Semantics {
        doc: DocumentId,
    },
    Language {
        doc: DocumentId,
    },
    Explorer,
    Roots,
    Permissions {
        root: RootId,
    },
    Tasks,
    Debug,
    Terminals,
    Terminal {
        id: u64,
    },
    Search,
    History,
    Vcs,
    /// Change marks of these documents (bounded by the open documents).
    VcsDiff {
        documents: Vec<DocumentId>,
    },
    Ai,
    Extensions,
    Registry {
        registry: RegistryKind,
    },
    Presentation,
    /// A workspace host reconnected or an epoch advanced: pull again.
    Resync {
        target: ExecutionTarget,
    },
    /// The connection state of a target changed.
    Target {
        target: ExecutionTarget,
    },
}

/// Which registry changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum RegistryKind {
    Commands,
    Providers,
    Capabilities,
    Presentation,
}
