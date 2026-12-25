use serde::{Deserialize, Serialize};

use super::{ContractVersion, DocumentId, ExecutionTarget, RootId};

/// Version of the invalidation vocabulary. 1.1 added `Toolchains`,
/// `Output` and `RegistryKind::OutputChannels` (PF-011); 1.2 added
/// `Notifications` (NF-R8); 1.3 added `RunConfigurations` (Phase 3 018); 1.4 added `Appearance` (NF-R13); 1.5 added `Artifacts` (Phase 3 021); 1.6 added `ExtensionSettings` (EM-004A); 1.7 added `Decorations` (EM-005A); 1.8 added `Tests` (Phase 3 026); 1.9 added `Coverage` (Phase 3 027); 1.10 added `Dependencies` (Phase 3 028); 1.11 added `Settings` (NF-R21); 1.12 added `Resources` (Phase 3 030); 1.13 added `Profiling` (Phase 3 031); 1.14 added `HttpClient` and `Documentation` (Phase 3 034); 1.15 added `RecentProjects` (Phase 3 035); 1.16 added `ProjectGenerators` (Phase 3 035 amendment); 1.17 added `Credentials` (Phase 3 036); 1.18 added `Hosting` (Phase 3 037); 1.19 added `AgentSessions` (AG-003); 1.20 added `Conversations` (AW-005); 1.21 added `Indexing` (P4-004); 1.22 added `Projects` (P4-007); 1.23 added `Services` (DS-002); 1.24 added `ServiceSamples` (DS-003).
pub const INVALIDATION_VERSION: ContractVersion = ContractVersion::new(1, 24);

/// Most setting ids one `ExtensionSettings` value names; more is sent as
/// an empty list, meaning every setting of the extension.
pub const MAX_SETTING_KEYS: usize = 32;

/// Longest output channel id an `Output` value carries.
pub const MAX_CHANNEL_ID: usize = 128;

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
    /// VCS change markers of these documents (bounded by the open documents).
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
    /// Discovered or managed toolchains, overrides or the tools resolved
    /// from them changed (since 1.1).
    Toolchains,
    /// New lines in one output channel (since 1.1).
    Output {
        channel: String,
    },
    /// Notifications were added, changed or removed (since 1.2).
    Notifications,
    /// Run and debug configurations, the selection or the toolbar state
    /// changed (since 1.3).
    RunConfigurations,
    /// The appearance of one slot changed (a selection, a setting or the
    /// built-in tables), or of every slot when `slot` is `None`: redraw
    /// icons and colours (since 1.4).
    Appearance {
        slot: Option<crate::appearance::Slot>,
    },
    /// Open artifacts, their inspections or virtual documents changed, or
    /// one became stale (since 1.5).
    Artifacts,
    /// Values of one extension's settings changed (since 1.6). `keys` are
    /// the changed setting ids, never values, at most
    /// [`MAX_SETTING_KEYS`]; empty means every setting of the extension.
    /// Providers re-read only these keys.
    ExtensionSettings {
        extension: String,
        keys: Vec<String>,
    },
    /// Computed decorations of one document can now be drawn where they
    /// were left out, or every document's changed (`None`) (since 1.7).
    Decorations {
        doc: Option<DocumentId>,
    },
    /// The test tree, a test's state or the test runs changed (since 1.8).
    Tests,
    /// Coverage results, or whether a covered file is stale, changed
    /// (since 1.9).
    Coverage,
    /// A project's dependency graph was read, resolved, failed or went
    /// stale (since 1.10).
    Dependencies,
    /// Sorite's own settings changed (since 1.11). `keys` are the changed
    /// dotted keys (`editor.tab_size`), never values, at most
    /// [`MAX_SETTING_KEYS`].
    Settings {
        keys: Vec<String>,
    },
    /// The resource monitor took a new sample (since 1.12). Marked only
    /// while it samples: when its view is shown, or the person asked for
    /// sampling while hidden.
    Resources,
    /// A profile or benchmark run started, finished, was imported or
    /// deleted (since 1.13).
    Profiling,
    /// An HTTP request was sent or finished, the history was cleared, or
    /// the selected environment or its providers changed (since 1.14).
    HttpClient,
    /// A documentation page fetch started or finished (since 1.14).
    Documentation,
    /// The recent projects list changed, here or in another window
    /// (since 1.15).
    RecentProjects,
    /// A project generator run (`cargo new`, `dotnet new`) started or
    /// finished (since 1.16).
    ProjectGenerators,
    /// The credential service opened, finished loading, or a change was
    /// confirmed or refused (since 1.17). Never carries a value.
    Credentials,
    /// Hosted repositories were found, a pull or merge request read
    /// finished, or a comment was sent or refused (since 1.18).
    Hosting,
    /// An agent session was approved, changed state or budget, or closed
    /// (since 1.19). Never carries a charter, value or audit record.
    AgentSessions,
    /// A conversation was created, changed, archived or deleted, or the
    /// store opened or closed (since 1.20). Never carries turn text.
    Conversations,
    /// The indexing coordinator's status, Power Save Mode or the indexing
    /// pause changed (since 1.21). Never carries paths or contents.
    Indexing,
    /// The logical project model changed (a new generation, its freshness,
    /// an active-context choice or a project setting) (since 1.22).
    Projects,
    /// A service connection's state, resources, details or operations
    /// changed (since 1.23). `nodes` are the resources that changed, at
    /// most [`super::MAX_CHANGED_NODES`]; empty means anything of the
    /// connection.
    Services {
        connection: super::ServiceConnectionId,
        nodes: Vec<super::NodeId>,
    },
    /// New measurements of a service connection's resources, or its
    /// measuring ended (since 1.24). Never carries a value.
    ServiceSamples {
        connection: super::ServiceConnectionId,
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
    /// An output channel appeared or went away (since 1.1).
    OutputChannels,
}
