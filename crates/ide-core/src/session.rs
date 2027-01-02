//! The IDE session: one workspace, its open documents, and the services
//! around them. This is the API the desktop UI drives. The UI thread owns
//! the documents; file reads and writes, directory listings, syntax parsing
//! and language-server processes run in the background. Results come back
//! through [`Ide::poll`] (call it when the waker fires) and are applied only
//! if the document, revision, workspace and service they were computed for
//! are still current.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_extensions::contracts::{BindingStatus, CapabilityBinding};
use ide_extensions::{
    ActiveContributions, CommandAction, Contributed, ExtensionRegistry, ExtensionSource,
    SettingContribution,
};
use ide_languages::lsp::{
    LanguageServiceManager, ManagerEvent, ServerConfig, ServiceKey, ServiceState, path_to_uri,
};
use ide_languages::provider::{
    CancelToken, DiscoveryReport, LanguageProvider, LanguageProviders, PROVIDER_CONTRACT_VERSION,
    ProviderError, ProviderId, ProviderRegistry, ProviderRole, RootMarker, SnapshotLimits,
};
use ide_languages::{
    Capability, CapabilitySet, DefinitionSource, DocumentCapabilities, GrammarId, HighlightClass,
    LanguageDefinition, LanguageId, LanguageRegistry, SyntaxEdit, SyntaxLimits, SyntaxService,
    SyntaxUpdate,
};
use ide_text::{
    AppliedChange, EditCommand, Movement, Revision, SaveMarker, Selection, SelectionSet,
    TextPosition, Utf16Position,
};

use crate::background::{Background, BackgroundLimits, Busy, Job, JobId, Outcome};
use crate::fsio::{Fingerprint, Probe};

use crate::commands::{CommandHandler, CommandRegistry};
use crate::config::{ConfigPaths, Settings};
use crate::decorations::{Decoration, PatternDecorationProvider, diagnostic_decorations};
use crate::documents::{
    DiagnosticsFreshness, DiskState, DocumentDiagnostic, DocumentId, ExternalVersion,
    MAX_MAPPED_EDITS, OpenDocument, OpenError, SaveError, Severity, SyntaxState, read_document,
};
use crate::profile::Profile;
use crate::subsystem::{Cx, Subsystem};
use crate::theme::{self, Theme, ThemeVariant};
use crate::trust::{Permission, Resolved, TrustStore};
use crate::workspace::{ExpandJob, NodeId, Workspace, WorkspaceError};

#[path = "transaction.rs"]
pub mod transaction;

#[path = "refactoring.rs"]
pub mod refactoring;

#[path = "transaction_save.rs"]
pub mod transaction_save;

#[path = "fileops.rs"]
pub mod fileops;

#[path = "recovery.rs"]
pub mod recovery;

#[path = "roots.rs"]
pub mod roots;

#[path = "search.rs"]
pub mod search;
#[path = "search_targets.rs"]
pub mod search_targets;

#[path = "watch.rs"]
pub mod watch;

#[path = "symbols.rs"]
pub mod symbols;

#[path = "history.rs"]
pub mod history;

#[path = "resources.rs"]
pub mod resources;

#[path = "vcs.rs"]
pub mod vcs;

#[path = "semantics.rs"]
pub mod semantics;

#[path = "inspection_registry.rs"]
pub mod inspection_registry;

#[path = "workspace_analysis.rs"]
pub mod workspace_analysis;

#[path = "architecture.rs"]
pub mod architecture;
#[path = "architecture_graphs.rs"]
pub mod architecture_graphs;
#[path = "build_reports.rs"]
pub mod build_reports;
#[path = "change_impact.rs"]
pub mod change_impact;
#[path = "components/mod.rs"]
pub mod components;
#[path = "frameworks.rs"]
pub mod frameworks;
#[path = "generated_code.rs"]
pub mod generated_code;
#[path = "guidance/mod.rs"]
pub mod guidance;
#[path = "history_context.rs"]
pub mod history_context;
#[path = "injection.rs"]
pub mod injection;
#[path = "markers.rs"]
pub mod markers;
#[path = "queries.rs"]
pub mod queries;
#[path = "snapshots.rs"]
pub mod snapshots;
#[path = "structural_search.rs"]
pub mod structural_search;
#[path = "structural_selection.rs"]
pub mod structural_selection;
#[path = "test_lab.rs"]
pub mod test_lab;
#[path = "unused_code.rs"]
pub mod unused_code;

#[path = "tasks.rs"]
pub mod tasks;

#[path = "templates.rs"]
pub mod templates;

#[path = "test_explorer.rs"]
pub mod test_explorer;

#[path = "coverage.rs"]
pub mod coverage;

#[path = "dependencies.rs"]
pub mod dependencies;

#[path = "analysis.rs"]
pub mod analysis;

#[path = "package_ops.rs"]
pub mod package_ops;

#[path = "accessibility.rs"]
pub mod accessibility;
#[path = "api_contracts.rs"]
pub mod api_contracts;
#[path = "binary_explorer.rs"]
pub mod binary_explorer;
#[path = "bookmarks.rs"]
pub mod bookmarks;
#[path = "clipboard_history.rs"]
pub mod clipboard_history;
#[path = "code_health.rs"]
pub mod code_health;
#[path = "crash_lab.rs"]
pub mod crash_lab;
#[path = "data_tools.rs"]
pub mod data_tools;
#[path = "documentation_checks.rs"]
pub mod documentation_checks;
#[path = "file_templates.rs"]
pub mod file_templates;
#[path = "font_files.rs"]
pub mod font_files;
#[path = "gherkin.rs"]
pub mod gherkin;
#[path = "hex_view.rs"]
pub mod hex_view;
#[path = "ignore_files.rs"]
pub mod ignore_files;
#[path = "image_files.rs"]
pub mod image_files;
#[path = "json_schema.rs"]
pub mod json_schema;
#[path = "localization.rs"]
pub mod localization;
#[path = "memory_layout.rs"]
pub mod memory_layout;
#[path = "migrations.rs"]
pub mod migrations;
#[path = "regex_play.rs"]
pub mod regex_play;
#[path = "schedules.rs"]
pub mod schedules;
#[path = "scratchpads.rs"]
pub mod scratchpads;
#[path = "smart_paste.rs"]
pub mod smart_paste;
#[path = "stylesheets/mod.rs"]
pub mod stylesheets;
#[path = "tables.rs"]
pub mod tables;

#[path = "pictures.rs"]
pub mod pictures;

#[path = "requirements.rs"]
pub mod requirements;

#[path = "settings_catalogue.rs"]
pub mod settings_catalogue;
#[path = "settings_transfer.rs"]
pub mod settings_transfer;

#[path = "resource_monitor.rs"]
pub mod resource_monitor;
/// Language servers that give way when memory is short.
#[path = "service_reclaim.rs"]
pub(crate) mod service_reclaim;

#[path = "profiling.rs"]
pub mod profiling;

#[path = "ai_models.rs"]
pub mod ai_models;
#[path = "credentials.rs"]
pub mod credentials;
#[path = "http_client.rs"]
pub mod http_client;

#[path = "documentation.rs"]
pub mod documentation;
#[path = "hosting.rs"]
pub mod hosting;
#[path = "project_model.rs"]
pub mod project_model;
#[path = "project_templates.rs"]
pub mod project_templates;
#[path = "recent_projects.rs"]
pub mod recent_projects;
#[path = "services/mod.rs"]
pub mod services;
#[path = "workspace_session.rs"]
pub mod workspace_session;

#[path = "supporting.rs"]
pub(crate) mod supporting;

#[path = "agent_ownership.rs"]
pub mod agent_ownership;
#[path = "agent_revisions.rs"]
pub mod agent_revisions;
#[path = "ai_providers.rs"]
pub mod ai_providers;
#[path = "analysis_leases.rs"]
pub mod analysis_leases;
#[path = "appearance_packs.rs"]
mod appearance_packs;
#[path = "declared_adapters.rs"]
pub(crate) mod declared_adapters;
#[path = "extension_data.rs"]
pub mod extension_data;
#[path = "extension_diagnostics.rs"]
pub mod extension_diagnostics;
#[path = "extension_disable.rs"]
pub mod extension_disable;
#[path = "extension_host.rs"]
pub(crate) mod extension_host;
#[path = "extension_packages.rs"]
pub mod extension_packages;
#[path = "extension_scopes.rs"]
pub mod extension_scopes;
#[path = "extension_settings.rs"]
pub(crate) mod extension_settings;
#[path = "extension_suggestions.rs"]
pub mod extension_suggestions;
#[path = "extension_surfaces.rs"]
pub mod extension_surfaces;
#[path = "feature_owners.rs"]
pub mod feature_owners;

#[path = "file_references.rs"]
pub(crate) mod file_references;
#[path = "linefiles.rs"]
pub(crate) mod linefiles;
#[path = "project_requirements.rs"]
pub mod project_requirements;
#[path = "project_setup.rs"]
pub mod project_setup;
#[path = "resolved_tools.rs"]
pub mod resolved_tools;
#[path = "tool_discovery.rs"]
pub mod tool_discovery;
#[path = "toolchain_install.rs"]
pub mod toolchain_install;

#[path = "terminals.rs"]
pub mod terminals;

#[path = "toolchains.rs"]
mod toolchains;

#[path = "debug.rs"]
pub mod debug;
#[cfg(feature = "remote-experiment")]
#[path = "elsewhere.rs"]
mod elsewhere;
#[cfg(not(feature = "extension-modules"))]
#[path = "extension_code_off.rs"]
mod extension_code_off;
#[cfg(feature = "extension-modules")]
#[path = "extension_modules.rs"]
pub mod extension_modules;
#[path = "prediction.rs"]
pub mod prediction;
#[path = "prediction_insight.rs"]
pub mod prediction_insight;
#[path = "replica.rs"]
pub mod replica;

use semantics::SemanticState;

/// Extensions compiled into the application. They go through the same
/// manifest validation as user extensions.
const BUNDLED_EXTENSIONS: &[&str] = &[
    include_str!("../../../extensions/editor/todo-highlights/extension.toml"),
    include_str!("../../../extensions/editor/error-lens/extension.toml"),
    include_str!("../../../extensions/version-control/git-lens/extension.toml"),
    include_str!("../../../extensions/editor/dependency-version-lens/extension.toml"),
    include_str!("../../../extensions/editor/icon-preview/extension.toml"),
    include_str!("../../../extensions/productivity/cron-studio/extension.toml"),
    include_str!("../../../extensions/editor/smart-paste/extension.toml"),
    include_str!("../../../extensions/api/openapi/extension.toml"),
    include_str!("../../../extensions/code-quality/architecture/extension.toml"),
    include_str!("../../../extensions/frameworks/dependency-injection/extension.toml"),
    include_str!("../../../extensions/build-tools/binary-explorer/extension.toml"),
    include_str!("../../../extensions/editor/hex-editor/extension.toml"),
    include_str!("../../../extensions/languages/json-schema/extension.toml"),
    include_str!("../../../extensions/testing/snapshot-testing/extension.toml"),
    include_str!("../../../extensions/build-tools/build-detective/extension.toml"),
    include_str!("../../../extensions/code-quality/generated-code/extension.toml"),
    include_str!("../../../extensions/debuggers/memory-layout/extension.toml"),
    include_str!("../../../extensions/debuggers/crash-lab/extension.toml"),
    include_str!("../../../extensions/code-quality/code-health/extension.toml"),
    include_str!("../../../extensions/code-quality/documentation/extension.toml"),
    include_str!("../../../extensions/frameworks/efcore/extension.toml"),
    include_str!("../../../extensions/frameworks/react/extension.toml"),
    include_str!("../../../extensions/frameworks/css-explorer/extension.toml"),
    include_str!("../../../extensions/code-quality/accessibility-lens/extension.toml"),
    include_str!("../../../extensions/testing/gherkin/extension.toml"),
    include_str!("../../../extensions/productivity/localization/extension.toml"),
    include_str!("../../../extensions/testing/test-lab/extension.toml"),
    include_str!("../../../extensions/testing/coverage-lens/extension.toml"),
    include_str!("../../../extensions/productivity/data-tools/extension.toml"),
    include_str!("../../../extensions/productivity/bookmarks-plus/extension.toml"),
    include_str!("../../../extensions/productivity/clipboard-history/extension.toml"),
    include_str!("../../../extensions/version-control/gitignore/extension.toml"),
    include_str!("../../../extensions/productivity/image-inspector/extension.toml"),
    include_str!("../../../extensions/productivity/font-inspector/extension.toml"),
    include_str!("../../../extensions/productivity/scratchpad/extension.toml"),
    include_str!("../../../extensions/productivity/scaffolding/extension.toml"),
    include_str!("../../../extensions/editor/colour-preview/extension.toml"),
    include_str!("../../../extensions/editor/literal-hints/extension.toml"),
    include_str!("../../../extensions/editor/unicode-inspector/extension.toml"),
    include_str!("../../../extensions/languages/web-files/extension.toml"),
    include_str!("../../../extensions/themes/solarized/extension.toml"),
    include_str!("../../../extensions/keymaps/intellij/extension.toml"),
    include_str!("../../../extensions/languages/rust/extension.toml"),
    include_str!("../../../extensions/languages/dotnet/extension.toml"),
    include_str!("../../../extensions/languages/python/extension.toml"),
    include_str!("../../../extensions/languages/java/extension.toml"),
    include_str!("../../../extensions/languages/javascript/extension.toml"),
    include_str!("../../../extensions/languages/cpp/extension.toml"),
    include_str!("../../../extensions/languages/sql/extension.toml"),
    include_str!("../../../extensions/languages/regex/extension.toml"),
    include_str!("../../../extensions/languages/container-files/extension.toml"),
    include_str!("../../../extensions/editor/rainbow/brackets/extension.toml"),
    include_str!("../../../extensions/editor/rainbow/indents/extension.toml"),
    include_str!("../../../extensions/editor/rainbow/csv/extension.toml"),
    include_str!("../../../extensions/version-control/git/extension.toml"),
    include_str!("../../../extensions/ai/sorite-ai/extension.toml"),
    include_str!("../../../extensions/ai/providers/openai/extension.toml"),
    include_str!("../../../extensions/ai/providers/anthropic/extension.toml"),
    include_str!("../../../extensions/ai/providers/openai-compatible/extension.toml"),
    include_str!("../../../extensions/ai/providers/local/extension.toml"),
];

/// The manifests of every extension this build contains, with those of the
/// services compiled into it.
pub fn bundled_extensions() -> impl Iterator<Item = &'static str> {
    BUNDLED_EXTENSIONS
        .iter()
        .chain(ide_services::MANIFESTS)
        .copied()
}

/// Longest key chord text [`Ide::set_keybinding`] accepts.
const MAX_CHORD_BYTES: usize = 64;
/// Most entries in `[keybindings]` [`Ide::set_keybinding`] adds.
const MAX_KEYBINDINGS: usize = 1_000;

/// Folders searched upwards from a file for a project root marker.
const ROOT_SEARCH_DEPTH: usize = 8;
/// Names read per folder when a marker is a file-name suffix.
const ROOT_SEARCH_ENTRIES: usize = 512;

/// A capability binding of an active extension and what the host made of
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityState {
    pub extension: String,
    pub binding: CapabilityBinding,
    pub status: BindingStatus,
}

/// Project discovery for the open workspace. Discovery is lazy: it starts
/// on the first [`Ide::request_projects`] and reads names only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ProjectsState {
    #[default]
    NotRequested,
    Discovering,
    Ready(DiscoveryReport),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    Info(String),
    Warning(String),
    Error(String),
}

impl Notice {
    pub fn text(&self) -> &str {
        match self {
            Notice::Info(t) | Notice::Warning(t) | Notice::Error(t) => t,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdeEvent {
    Notice(Notice),
    /// The UI should show this document (after go-to-definition or an
    /// asynchronous open).
    Navigate(DocumentId),
    /// An asynchronous save finished.
    Saved(DocumentId),
    /// An asynchronous save failed; conflicts carry the external version.
    SaveFailed {
        id: DocumentId,
        error: SaveError,
    },
    /// Something visible changed (diagnostics, service state).
    Changed,
    /// A language server proposed edits (rename, code action): show them
    /// for review before applying.
    Review(Box<transaction::EditProposal>),
}

/// Semantic (language-server) status of a document, for the status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemanticStatus {
    /// The language has no configured server.
    NoServer,
    DisabledByProfile {
        server: String,
    },
    /// Workspace is restricted; servers may execute workspace code.
    RestrictedWorkspace {
        server: String,
    },
    /// File is outside the open workspace.
    OutsideWorkspace,
    /// The document is a large document (see
    /// [`crate::documents::OpenDocument::is_large`]): the server is not
    /// given its text. A document already given to its server keeps it if
    /// edits make it large; one that is large is not given to it later.
    LargeDocument {
        server: String,
    },
    Service {
        server: String,
        state: ServiceState,
        capabilities: CapabilitySet,
        /// Still starting after its ordinary time, and at work.
        slow_start: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageStatus {
    pub language: String,
    /// Grammar in use, if the document is being parsed.
    pub grammar: Option<GrammarId>,
    /// The language has a grammar but the document exceeds
    /// [`ide_languages::syntax::MAX_SYNTAX_BYTES`].
    pub syntax_too_large: bool,
    pub semantic: SemanticStatus,
    /// A lockfile: the tool that writes it and the command that
    /// regenerates it (shown, never run by Sorite).
    pub generated: Option<ide_languages::formats::Lockfile>,
    /// The language server was declared by an extension (PF-014):
    /// "third-party, from <extension name>".
    pub third_party: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum CloseError {
    #[error("{0} has unsaved changes")]
    Unsaved(String),
}

#[derive(Debug, thiserror::Error)]
pub enum OpenWorkspaceError {
    #[error("save or discard unsaved changes before opening another folder")]
    UnsavedDocuments,
    #[error(transparent)]
    Workspace(#[from] WorkspaceError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandOutcome {
    Done,
    /// A UI command (dialogs, panels); the caller handles it.
    NotHandledByCore,
}

pub use crate::access::Authorization;
pub use toolchains::{ToolchainReach, ToolchainUse};

/// Options for constructing an [`Ide`].
pub struct IdeOptions {
    pub config: ConfigPaths,
    /// Profile id overriding settings (e.g. `--profile rust`).
    pub profile: Option<String>,
    /// Replace language servers (tests and benchmarks use the fake server).
    pub server_overrides: Vec<(LanguageId, Option<ServerConfig>)>,
    /// Called from background threads when [`Ide::poll`] has work.
    pub waker: Box<dyn Fn() + Send + Sync>,
    /// Bounds of the background file workers.
    pub background: BackgroundLimits,
    /// Extra trusted provider implementations (tests use fakes). Manifests
    /// can reference them like bundled providers.
    pub providers: Vec<Arc<dyn LanguageProvider>>,
    /// Extra manifests treated as bundled (tests).
    pub extra_extensions: Vec<String>,
    /// Indexers the coordinator runs (P4-004 registers none in product
    /// builds; tests add their own).
    pub indexers: Vec<Arc<dyn crate::indexing::Indexer>>,
    /// Computed decoration providers compiled in (`sorite.decorations` 2):
    /// the `editor-decorations` crate's by default; tests add their own.
    pub decoration_providers: Vec<std::sync::Arc<dyn ide_contracts::decorations::ScanProvider>>,
    /// Line decoration providers compiled in (`sorite.decorations` 3), from
    /// the same crate.
    pub line_providers: Vec<std::sync::Arc<dyn ide_contracts::decorations::LineProvider>>,
    /// Bounds of the workspace listing used for project discovery.
    pub snapshot_limits: SnapshotLimits,
    /// Bounds of the unsaved-changes recovery store.
    pub recovery: recovery::RecoveryLimits,
    /// Bounds of task execution.
    pub tasks: tasks::TaskLimits,
    /// Bounds of debug sessions.
    pub debug: debug::DebugLimits,
    /// Bounds of one debugger prediction.
    pub prediction: ide_languages::predict::PredictLimits,
    /// The user's global Git excludes (tests pin a file or none).
    pub global_excludes: crate::exclusions::GlobalExcludes,
    /// Bounds of the file system watcher.
    pub watch: watch::WatchLimits,
    /// Bounds of version control.
    pub vcs: vcs::VcsLimits,
    /// Version control providers after Git (tests add a synthetic one).
    pub vcs_providers: Vec<Arc<dyn ide_vcs::VcsProvider>>,
    /// Git to run; `None` looks on `PATH` (absolute entries only).
    pub git: Option<PathBuf>,
    /// The machine toolchain discovery looks at; `None`: this process's
    /// (tests describe a synthetic one).
    pub toolchain_host: Option<ide_toolchains::Host>,
    /// Managed installations: catalogue, network and platform (tests use
    /// a fixture).
    pub managed_toolchains: toolchain_install::ManagedOptions,
    /// Where secrets are kept: the operating system's store, or a given
    /// one (tests).
    pub credentials: credentials::CredentialChoice,
    /// Folders searched in order for Sorite's own extensions of language
    /// servers. Code from here runs inside the server, so a folder inside
    /// an open workspace is never used.
    pub server_extensions: Vec<PathBuf>,
    /// What an application read ahead for this session; `None`: the
    /// session reads it.
    pub prepared: Option<crate::prepare::Prepared>,
}

impl std::fmt::Debug for IdeOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IdeOptions")
            .field("config", &self.config)
            .field("profile", &self.profile)
            .finish()
    }
}

impl IdeOptions {
    pub fn new(config: ConfigPaths) -> Self {
        Self {
            server_extensions: vec![config.server_extensions()],
            config,
            profile: None,
            server_overrides: Vec::new(),
            providers: Vec::new(),
            extra_extensions: Vec::new(),
            indexers: Vec::new(),
            decoration_providers: default_decoration_providers(),
            line_providers: default_line_providers(),
            snapshot_limits: SnapshotLimits::default(),
            recovery: recovery::RecoveryLimits::default(),
            tasks: tasks::TaskLimits::default(),
            debug: debug::DebugLimits::default(),
            prediction: ide_languages::predict::PredictLimits::default(),
            global_excludes: crate::exclusions::GlobalExcludes::default(),
            watch: watch::WatchLimits::default(),
            vcs: vcs::VcsLimits::default(),
            vcs_providers: Vec::new(),
            git: None,
            toolchain_host: None,
            managed_toolchains: toolchain_install::ManagedOptions::default(),
            credentials: credentials::CredentialChoice::System,
            waker: Box::new(|| {}),
            background: BackgroundLimits::default(),
            prepared: None,
        }
    }
}

/// What a background job was started for.
#[derive(Debug)]
enum PendingJob {
    Open {
        epoch: u64,
        /// The path as requested (before canonicalisation).
        path: PathBuf,
        /// Place the caret here once open (go to definition).
        reveal: Option<Utf16Position>,
    },
    Reload {
        doc: DocumentId,
        revision: Revision,
        /// Started by the external-change check, not by the user.
        automatic: bool,
    },
    Save {
        doc: DocumentId,
        marker: SaveMarker,
        path: PathBuf,
    },
    Probe {
        doc: DocumentId,
        known: Fingerprint,
    },
    List {
        root: crate::workspace::RootId,
        job: ExpandJob,
    },
    /// Folders to add, or a saved definition, resolving.
    Roots {
        kind: roots::RootRequestKind,
        generation: u64,
        epoch: u64,
    },
    Discover {
        epoch: u64,
        providers: u64,
    },
    FileOp {
        epoch: u64,
        op: fileops::FileOp,
    },
    Recovery {
        key: String,
        /// A write of this document at this revision (`None`: a removal).
        write: Option<(DocumentId, ide_text::Revision)>,
    },
    Search {
        epoch: u64,
        /// Text searches: which one (older ones are dropped).
        generation: Option<u64>,
        /// A refresh of files that changed after the search (P4-018).
        refresh: bool,
    },
    /// An agent tool's listing or search, for this call, started under
    /// this permission epoch.
    AgentScan {
        call: u64,
        epoch: u64,
    },
    /// A file an analysis lease opens (P4-034B).
    Analyse {
        epoch: u64,
        path: PathBuf,
    },
    /// A local history job; reads name the entry they read.
    History {
        read: Option<String>,
    },
    /// A resource transaction (or its undo).
    Resources {
        id: resources::ResourceTxnId,
        mode: resources::Mode,
        epoch: u64,
    },
    /// An extension package being checked, installed or removed (P4-035).
    ExtensionPackage,
    /// The mapping file of a chosen icon pack, by id (P4-035).
    IconPack(String),
    Picture,
    Data,
    /// A question about an API description (P4E-017).
    Api,
    JsonSchema,
    /// A graph of what depends on what (P4E-002).
    Graph,
    /// A question of the Regex Playground (P4E-009): a try, or a look for
    /// the pattern at a place.
    Regex,
    /// A file that Binary Explorer reads (P4E-012).
    Binary,
    /// The types of a program, or the fields of one (P4E-056).
    Layout,
    /// What a program was doing when it crashed (P4E-055).
    Crash,
    /// Which files deserve attention (P4E-004).
    CodeHealth,
    /// Documentation that is checked (P4E-008).
    Documentation,
    StyleSheets,
    Accessibility,
    Gherkin,
    Localization,
    /// Migrations that are read from the source (P4E-015).
    Migrations,
    /// A build report that is read (P4E-054).
    BuildReport,
    /// Generated files that are looked for (P4E-057).
    GeneratedCode,
    /// Snapshot files that are read (P4E-065).
    Snapshots,
    /// Bytes of a file that is shown as bytes (P4E-058).
    Bytes,
    /// The ways to paste a text (P4E-051).
    Paste,
    /// What ignore rules would hide (P4E-029).
    IgnoreRules,
    /// The list of scratches (P4E-044).
    Scratches,
    /// Records of a CSV file (P4E-052).
    Table,
    /// A journalled save of a transaction (or the resolution of an
    /// interrupted one).
    SaveSet(transaction_save::SavePending),
}

impl PendingJob {
    fn document(&self) -> Option<DocumentId> {
        match self {
            PendingJob::Reload { doc, .. }
            | PendingJob::Save { doc, .. }
            | PendingJob::Probe { doc, .. } => Some(*doc),
            PendingJob::Open { .. }
            | PendingJob::List { .. }
            | PendingJob::Discover { .. }
            | PendingJob::Roots { .. }
            | PendingJob::FileOp { .. }
            | PendingJob::Recovery { .. }
            | PendingJob::Search { .. }
            | PendingJob::AgentScan { .. }
            | PendingJob::Analyse { .. }
            | PendingJob::History { .. }
            | PendingJob::Resources { .. }
            | PendingJob::ExtensionPackage
            | PendingJob::IconPack(_)
            | PendingJob::Picture
            | PendingJob::Data
            | PendingJob::Api
            | PendingJob::JsonSchema
            | PendingJob::Graph
            | PendingJob::Regex
            | PendingJob::Binary
            | PendingJob::Layout
            | PendingJob::Crash
            | PendingJob::CodeHealth
            | PendingJob::Documentation
            | PendingJob::StyleSheets
            | PendingJob::Accessibility
            | PendingJob::Gherkin
            | PendingJob::Localization
            | PendingJob::Migrations
            | PendingJob::Snapshots
            | PendingJob::BuildReport
            | PendingJob::GeneratedCode
            | PendingJob::Bytes
            | PendingJob::Paste
            | PendingJob::IgnoreRules
            | PendingJob::Scratches
            | PendingJob::Table
            | PendingJob::SaveSet(_) => None,
        }
    }
}

/// Bytes of a newly opened document highlighted before the editor asks.
const INITIAL_SYNTAX_WINDOW: usize = 64 * 1024;

/// Result of [`Ide::open_file_async`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenRequest {
    /// Already open under this exact path.
    Existing(DocumentId),
    /// Reading in the background; [`IdeEvent::Navigate`] follows.
    Started,
}

pub struct Ide {
    /// What changed since consumers last drained (ADR 0052).
    pub(crate) invalidations: crate::invalidations::Invalidations,
    pub(crate) access: crate::access::AccessState,
    paths: ConfigPaths,
    settings: Settings,
    /// Compiled `[files] associations` (explicit language overrides).
    associations: crate::config::Associations,
    profiles: Vec<Profile>,
    profile: Profile,
    base_languages: LanguageRegistry,
    languages: LanguageRegistry,
    /// Trusted provider implementations; manifests refer to them by id.
    providers: ProviderRegistry,
    pub(crate) server_extensions: Vec<PathBuf>,
    server_overrides: Vec<(LanguageId, Option<ServerConfig>)>,
    projects: ProjectsState,
    /// The last report while a manifest change re-runs discovery: still
    /// right for choosing which project the active file belongs to.
    stale_projects: Option<DiscoveryReport>,
    /// The running discovery, cancelled when its inputs change.
    discovery: Option<(JobId, CancelToken)>,
    /// Bumped when the set of active providers changes.
    providers_generation: u64,
    snapshot_limits: SnapshotLimits,
    settings_contributions: Vec<Contributed<SettingContribution>>,
    /// Every capability binding of the active extensions and what became
    /// of it.
    capability_states: Vec<CapabilityState>,
    extensions: ExtensionRegistry,
    themes: Vec<Theme>,
    theme: Theme,
    /// Subsystem: pattern and computed decorations with their checkpoint
    /// caches (EM-005A).
    decorations: crate::decorations::Decorations,
    pub(crate) commands: CommandRegistry,
    pub(crate) trust: TrustStore,
    /// The workspace's root folders in the user's order (empty: nothing
    /// open). The first is the primary root that single-folder callers see
    /// through [`Ide::workspace`]. See [`roots`].
    roots: Vec<Workspace>,
    next_root: u64,
    /// Saved definition file of the open workspace, if it came from one.
    definition: Option<PathBuf>,
    /// Bumped whenever the set or order of roots changes.
    roots_generation: u64,
    /// Root additions and definition loads resolving in the background.
    root_requests: roots::RootRequests,
    documents: BTreeMap<DocumentId, OpenDocument>,
    next_document: u64,
    services: LanguageServiceManager,
    reported_failures: HashSet<ServiceKey>,
    /// Outstanding semantic requests, popups and the problems store.
    semantic: SemanticState,
    /// Task configurations, runs and their queue.
    tasks: tasks::TaskState,
    terminals: terminals::TerminalState,
    debug: debug::DebugState,
    prediction: prediction::PredictionState,
    /// The shared ignore and exclusion service (explorer, search, scans,
    /// watcher).
    exclusions: crate::exclusions::Exclusions,
    /// The shared file system watcher.
    watch: watch::WatchState,
    /// Version control: providers, repositories and status.
    vcs: vcs::VcsState,
    tools: tool_discovery::ToolDiscovery,
    managed: toolchain_install::ManagedState,
    /// The workspace symbol query.
    symbols: symbols::SymbolState,
    /// Local history (off until turned on per root).
    history: history::HistoryState,
    /// File operation transactions.
    resources: resources::ResourceState,
    /// Proposals waiting for review, change journals (PF-008).
    pub(crate) proposals: crate::proposals::ProposalStore,
    pub(crate) capabilities: crate::capabilities::CapabilityState,
    /// The AI session: every AI run, owned and polled here (PF-015).
    /// `None` only while [`Ide::with_ai`] lends it out.
    pub(crate) ai: Option<Box<crate::ai_session::AiSession>>,
    /// Views, activities, status items and settings sections (PF-010).
    pub(crate) presentation: crate::presentation::PresentationRegistry,
    pub(crate) output: crate::output::OutputLog,
    pub(crate) notifications: crate::notifications::Notifications,
    pub(crate) run_configs: crate::run_configs::RunConfigState,
    pub(crate) test_explorer: crate::test_explorer::TestExplorer,
    pub(crate) coverage: crate::coverage::CoverageState,
    pub(crate) dependencies: crate::dependencies::DependencyState,
    /// In-process language analysers (ADR 0095).
    pub(crate) analysis: analysis::AnalysisState,
    /// The resource monitor (Phase 3 030).
    pub(crate) resource_monitor: resource_monitor::ResourceMonitor,
    pub(crate) profiling: profiling::ProfilingState,
    pub(crate) http: http_client::HttpClientState,
    pub(crate) documentation: documentation::DocumentationState,
    /// Hosted Git services: GitHub and GitLab over Git (037).
    pub(crate) hosting: hosting::HostingState,
    /// Service connections, their resources and operations (DS-002).
    pub(crate) service_connections: services::ServicesState,
    pub(crate) recent: recent_projects::RecentProjectsState,
    pub(crate) scaffolds: project_templates::ProjectTemplatesState,
    /// The workspace's persistent index store (P4-003).
    pub(crate) index_stores: crate::index_store::IndexStores,
    /// The indexing coordinator (P4-004).
    pub(crate) indexing: crate::indexing::Indexing,
    /// The shared credential service (036).
    pub(crate) credentials: credentials::CredentialState,
    /// Agent sessions (AG-003): created on the first approved charter,
    /// never while AI is off.
    pub(crate) agent_sessions: Option<crate::agent_sessions::AgentSessions>,
    pub(crate) ai_workbench: crate::ai_workbench::AiWorkbench,
    /// Agent definitions, skills and instructions, while shown (P4-035A).
    pub(crate) guidance: Option<Box<guidance::Guidance>>,
    /// The folders' MCP client configuration, once looked at (P4-035A).
    pub(crate) mcp_inspection: Option<crate::ai_exposure::McpInspection>,
    /// The conversation store (AW-005): opened when the AI workbench is
    /// first used, closed (files kept) when AI is turned off.
    pub(crate) conversations: Option<crate::conversation_store::ConversationStore>,
    pub(crate) project_model: crate::project_model::ProjectModelState,
    #[cfg(feature = "extension-modules")]
    pub(crate) modules: extension_modules::ModuleState,
    pub(crate) workspace_session: crate::workspace_session::WorkspaceSession,
    /// Subject ids handed out for context actions (AW-003): a bounded table.
    pub(crate) subjects: crate::subjects::Subjects,
    pub(crate) breakpoints: crate::breakpoints::BreakpointStore,
    pub(crate) appearance: crate::appearance::Appearance,
    /// Icons of contributed packs, drawn on a thread of their own.
    icon_images: Arc<crate::icon_images::IconImages>,
    pictures: pictures::Pictures,
    /// The Regex Playground (P4E-009).
    regex_play: regex_play::RegexPlay,
    /// Binary Explorer (P4E-012).
    binary_explorer: binary_explorer::Exploring,
    /// Memory Layout (P4E-056).
    memory_layout: memory_layout::Laying,
    /// Crash Lab (P4E-055).
    crash_lab: crash_lab::Lab,
    /// Code Health (P4E-004).
    code_health: code_health::Overview,
    /// Sorite Documentation (P4E-008).
    documentation_checks: documentation_checks::Checking,
    css_explorer: stylesheets::Exploring,
    accessibility: accessibility::Lens,
    gherkin: gherkin::Gherkin,
    localization: localization::Localization,
    migrations: migrations::Migrations,
    /// Build Detective (P4E-054).
    build_reports: build_reports::Detective,
    /// Generated Code Explorer (P4E-057).
    generated_code: generated_code::Generated,
    /// Snapshot Testing (P4E-065).
    snapshots: snapshots::Snapshots,
    /// Files that are shown as bytes (P4E-058).
    hex_view: hex_view::HexView,
    json_schemas: json_schema::JsonSchemas,
    /// Clipboard History (P4E-043).
    clipboard_history: clipboard_history::ClipboardHistory,
    /// Scratchpad (P4E-044).
    scratchpads: scratchpads::Scratchpads,
    /// Smart Paste (P4E-051).
    smart_paste: smart_paste::SmartPaste,
    /// Cron Studio (P4E-062).
    schedules: schedules::Schedules,
    /// The last question to the Data Tools (P4E-007).
    api: api_contracts::ApiContracts,
    graphs: architecture_graphs::Graphs,
    /// Dependency Injection Explorer (P4E-061).
    injection: injection::Injecting,
    components: components::Exploring,
    /// Whether Test Lab is on (P4E-014).
    test_lab: bool,
    data_tools: data_tools::DataTools,
    /// Gitignore Generator (P4E-029).
    ignore_files: ignore_files::IgnoreFiles,
    /// Whether the Image Inspector is on (P4E-037).
    image_files: bool,
    /// Whether the Font Inspector is on (P4E-038).
    font_files: bool,
    /// Project and File Templates (P4E-039).
    file_templates: file_templates::FileTemplates,
    tables: tables::Tables,
    bookmarks: bookmarks::Bookmarks,
    pub(crate) artifacts: crate::artifacts::ArtifactState,
    /// Wakes the UI from background threads.
    waker: Arc<dyn Fn() + Send + Sync>,
    syntax: SyntaxService,
    /// Structured documents (JSON, YAML, TOML, Markdown) and schemas.
    supporting: supporting::SupportingState,
    /// Execution targets of the root folders and their connection state
    /// (kernel, PF-006A).
    pub(crate) targets: crate::targets::Targets,
    /// Events produced outside a poll (a Markdown link followed from a
    /// command), delivered by the next [`Ide::poll`].
    pub(crate) pending_events: Vec<IdeEvent>,
    background: Background,
    /// What each background job was for, to apply or drop its result.
    jobs: HashMap<JobId, PendingJob>,
    /// Documents saved again while a save was in flight.
    resave: HashSet<DocumentId>,
    /// Bumped whenever the workspace or any of its permissions changes, so
    /// work authorised earlier can be recognised and dropped.
    permission_epoch: u64,
    /// Bumped only when another folder is opened.
    workspace_epoch: u64,
    /// Files open for analysis without a tab (P4-034B).
    analysis_leases: analysis_leases::AnalysisLeases,
    extension_packages: extension_packages::ExtensionPackages,
    extension_suggestions: extension_suggestions::SuggestionState,
    next_tag: u64,
    pub(crate) notices: Vec<Notice>,
    /// EditorConfig properties per open document (read on open, again on
    /// save, and dropped when an `.editorconfig` is saved).
    pub(crate) editorconfigs:
        std::sync::Mutex<HashMap<DocumentId, Arc<crate::editorconfig::EditorConfig>>>,
    /// Saved toolchain choices per (workspace, project).
    selections: toolchains::Selections,
    tool_selections: toolchains::ToolSelections,
    /// Overrides set from the Development Environment view (user scope).
    saved_overrides: Vec<toolchains::SavedOverride>,
    requirements: project_requirements::RequirementState,
    /// Largest file opened, reloaded or compared, in bytes.
    max_document_bytes: usize,
    /// Applied edit transactions, for multi-file undo.
    journal: transaction::Journal,
    /// Numbering for untitled documents.
    next_untitled: u64,
    recovery: recovery::RecoveryState,
    search: search::SearchStateHolder,
    keymap: crate::keybindings::Keymap,
    /// Agent listings and searches on the scan pool, by tool call.
    agent_scans: AgentScans,
}

/// Agent tool scans: running ones (to cancel) and finished results not
/// yet taken by the tool host.
#[derive(Debug, Default)]
struct AgentScans {
    running: HashMap<u64, (JobId, std::sync::Arc<std::sync::atomic::AtomicBool>)>,
    done: HashMap<u64, Result<ide_ai::tools::ToolOutput, ide_ai::tools::ToolError>>,
}

impl std::fmt::Debug for Ide {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ide")
            .field("profile", &self.profile.id)
            .field(
                "roots",
                &self.roots.iter().map(Workspace::root).collect::<Vec<_>>(),
            )
            .field("documents", &self.documents.len())
            .finish()
    }
}

impl Ide {
    /// The UI waker, for a worker that answers later.
    pub(crate) fn waker_handle(&self) -> Arc<dyn Fn() + Send + Sync> {
        Arc::clone(&self.waker)
    }
}

impl Ide {
    /// Build a session. Configuration problems are reported as notices and
    /// replaced by safe defaults; construction itself does not fail and does
    /// no network or process activity.
    pub fn new(options: IdeOptions) -> Self {
        let paths = options.config;
        let recovery = recovery::RecoveryState::new(paths.recovery(), options.recovery);
        let mut notices: Vec<Notice> = recovery.damaged_notice().into_iter().collect();
        let mut settings = Settings::load(&paths.settings()).unwrap_or_else(|err| {
            notices.push(Notice::Error(format!(
                "{err}; using default settings. The file stays as it is; if you change a \
                 setting, it is first copied to {}",
                paths.settings().with_extension("toml.damaged").display()
            )));
            Settings::default()
        });
        // In memory only: saved with the next change, and harmless to
        // repeat until then.
        settings.migrate_legacy();
        let (profiles, profile_errors) = Profile::load_all(&paths.profiles());
        notices.extend(
            profile_errors
                .into_iter()
                .map(|e| Notice::Warning(e.to_string())),
        );
        let wanted = options.profile.unwrap_or_else(|| settings.profile.clone());
        let profile = profiles
            .iter()
            .find(|p| p.id == wanted)
            .cloned()
            .unwrap_or_else(|| {
                notices.push(Notice::Warning(format!(
                    "profile `{wanted}` not found; using `generic`"
                )));
                profiles
                    .iter()
                    .find(|p| p.id == "generic")
                    .cloned()
                    .expect("generic profile is built in")
            });
        let trust = TrustStore::load(&paths.trust()).unwrap_or_else(|err| {
            notices.push(Notice::Error(format!(
                "{err}; all workspaces are restricted and sharing is off"
            )));
            TrustStore::unavailable(&paths.trust(), err.to_string())
        });
        if trust.is_migrated() {
            notices.push(Notice::Info(
                "Trust settings use an older format; they will be upgraded on the next change"
                    .into(),
            ));
        }

        let base_languages = LanguageRegistry::with_builtins();
        let mut providers = ProviderRegistry::bundled();
        for provider in options.providers {
            if let Err(err) = providers.register(provider) {
                notices.push(Notice::Warning(err.to_string()));
            }
        }

        // No workspace yet: the default, profile and global layers
        // (EM-012); a global enable wins over the profile.
        let mut disabled = settings.initially_disabled();
        disabled.extend(
            profile
                .extensions
                .disabled
                .iter()
                .filter(|id| !settings.enabled_extensions.contains(*id))
                .cloned(),
        );
        let (installs, installs_error) =
            ide_extensions::Installations::load(&paths.extension_installs());
        let (grants, grants_error) = ide_extensions::Grants::load(&paths.extension_grants());
        for (path, error) in [
            (paths.extension_installs(), installs_error),
            (paths.extension_grants(), grants_error),
        ] {
            let Some(error) = error else { continue };
            if let Err(e) = crate::config::keep_damaged(&path) {
                log::warn!("no copy of a damaged file: {e}");
            }
            notices.push(Notice::Warning(format!(
                "Extension permissions were reset: {error}"
            )));
        }
        // No folder is open yet: grants for "no workspace" until one is.
        let mut extensions = ExtensionRegistry::with_identity(installs, grants, "");
        let checked = options.prepared.map_or_else(
            crate::prepare::check_all,
            crate::prepare::Prepared::manifests,
        );
        for (manifest, checked) in bundled_extensions().zip(checked) {
            extensions.add_checked(ExtensionSource::Bundled, manifest, checked, &disabled);
        }
        for manifest in &options.extra_extensions {
            extensions.add(ExtensionSource::Bundled, manifest, &disabled);
        }
        // Before reading them: finish what a crash left half done.
        ide_extensions::package::recover(&extension_packages::folders(&paths));
        if let Err(err) = extensions.discover(&paths.extensions(), &disabled) {
            notices.push(Notice::Warning(format!(
                "could not read extensions from {}: {err}",
                paths.extensions().display()
            )));
        }
        if let Err(err) = extensions
            .installations_mut()
            .save(&paths.extension_installs())
        {
            notices.push(Notice::Warning(format!(
                "could not save extension installations: {err}"
            )));
        }
        extensions.finish_loading();
        for record in extensions.records() {
            for note in &record.notes {
                notices.push(Notice::Info(format!("{}: {note}", record.id)));
            }
        }

        let (mut selections, selections_error) = toolchains::load(&paths.toolchain_selections());
        let mut tool_selections = toolchains::load_tools(&paths.toolchain_selections());
        let mut saved_overrides = toolchains::load_overrides(&paths.toolchain_selections());
        // Before anything can start from the old place.
        let managed_layout = (options.managed_toolchains.layout.clone())
            .unwrap_or_else(|| toolchain_install::layout_for(&paths));
        let relocation = ide_toolchains::install::relocate::relocate(&managed_layout);
        toolchains::follow_moved(
            &managed_layout,
            &paths.toolchain_selections(),
            &mut selections,
            &mut tool_selections,
            &mut saved_overrides,
        );
        if let Some(notice) = toolchain_install::relocation_notice(&managed_layout, &relocation) {
            notices.push(notice);
        }
        if let Some(err) = selections_error {
            notices.push(Notice::Warning(format!(
                "Saved toolchain choices were ignored: {err}"
            )));
        }
        let waker: Arc<dyn Fn() + Send + Sync> = Arc::from(options.waker);
        let manager_waker = Arc::clone(&waker);
        let git_provider = match options.git.clone() {
            Some(git) => ide_vcs_git::GitProvider::new(Some(git), options.global_excludes.clone()),
            // Through the toolchain service's Git probes (a quick discovery
            // that runs nothing), the first time version control needs Git:
            // not at session creation (R-23).
            None => {
                let host = options
                    .toolchain_host
                    .clone()
                    .unwrap_or_else(ide_toolchains::Host::current);
                let overrides =
                    toolchains::user_overrides(&settings, &saved_overrides, &managed_layout);
                ide_vcs_git::GitProvider::lazy(
                    move || ide_vcs_git::command::find_git(&host, &overrides),
                    options.global_excludes.clone(),
                )
            }
        };
        let mut vcs_providers: Vec<Arc<dyn ide_vcs::VcsProvider>> = vec![Arc::new(git_provider)];
        vcs_providers.extend(options.vcs_providers);
        let vcs = vcs::VcsState::new(vcs_providers, options.vcs, Arc::clone(&waker));
        for refused in vcs.refused() {
            notices.push(Notice::Warning(refused.reason.clone()));
        }
        let syntax = SyntaxService::new(SyntaxLimits::default(), Arc::clone(&waker));
        let syntax_trees = syntax.trees();
        let mut services = LanguageServiceManager::new(
            service_reclaim::service_policy(&profile, settings.language_servers.mode),
            move || manager_waker(),
        );
        services.set_cpu_probe(Arc::new(crate::metrics::tree_cpu_ns));
        // Whatever starts programs for agents starts them from one pool, so
        // that a session's limits hold for its debugging, tests, builds,
        // listings and conversions of profiles together, and keeps residual records of their trees in
        // one folder (ADR 0102), created with the first one.
        let agent_pool = Arc::<ide_process::budget::Pool>::default();
        let agent_records = paths.cache_base().join("agent-trees");
        let over_agents = || {
            ide_process::Supervisor::new()
                .with_agent_pool(Arc::clone(&agent_pool))
                .with_record_dir(agent_records.clone())
        };
        let mut ide = Self {
            selections,
            tool_selections,
            saved_overrides,
            requirements: project_requirements::RequirementState::default(),
            services,
            syntax,
            supporting: supporting::SupportingState {
                structured: ide_languages::structured::StructuredService::new(
                    ide_languages::structured::Limits::default(),
                    Arc::clone(&waker),
                ),
                wanted: supporting::Wanted::default(),
                structured_pending: BTreeSet::new(),
                schema_associations: ide_schemas::Associations::new(&settings.schemas.associations),
                contributed_schemas: Vec::new(),
                contributed_references: Vec::new(),
                references: Vec::new(),
                templates: Vec::new(),
                contribution_problems: Vec::new(),
                schema_cache: supporting::SchemaCache::default(),
                project_schemas: HashMap::new(),
                project_schemas_edited: false,
                schema_download: None,
            },
            targets: Default::default(),
            pending_events: Vec::new(),
            background: Background::new(options.background, Arc::clone(&waker)),
            watch: watch::WatchState::new(options.watch, Arc::clone(&waker)),
            symbols: symbols::SymbolState::default(),
            history: history::HistoryState::default(),
            resources: resources::ResourceState::default(),
            proposals: crate::proposals::ProposalStore::default(),
            capabilities: crate::capabilities::CapabilityState::builtin(),
            ai: Some(Box::new(crate::ai_session::AiSession::new(Arc::clone(
                &waker,
            )))),
            presentation: crate::presentation::PresentationRegistry::builtin(),
            output: crate::output::OutputLog::default(),
            notifications: crate::notifications::Notifications::default(),
            run_configs: crate::run_configs::RunConfigState::new(&paths),
            test_explorer: crate::test_explorer::TestExplorer::new(),
            coverage: crate::coverage::CoverageState::new(),
            dependencies: crate::dependencies::DependencyState::new(over_agents()),
            resource_monitor: resource_monitor::ResourceMonitor::new(),
            profiling: profiling::ProfilingState::new(),
            http: http_client::HttpClientState::new(),
            documentation: documentation::DocumentationState::new(),
            hosting: hosting::HostingState::new(),
            service_connections: services::ServicesState::load(
                paths.service_connections(),
                paths.service_files(),
                paths.service_runs(),
            ),
            analysis: analysis::AnalysisState::new(),
            recent: recent_projects::RecentProjectsState::new(&paths),
            scaffolds: project_templates::ProjectTemplatesState::new(),
            index_stores: crate::index_store::IndexStores::new(
                paths.cache_base(),
                Arc::clone(&waker),
            ),
            indexing: crate::indexing::Indexing::new(
                crate::indexing::standard_indexers(
                    &options.indexers,
                    &settings.search,
                    &base_languages,
                    syntax_trees,
                ),
                Arc::clone(&waker),
            ),
            credentials: credentials::CredentialState::new(
                &paths,
                options.credentials.clone(),
                Arc::clone(&waker),
            ),
            agent_sessions: None,
            ai_workbench: crate::ai_workbench::AiWorkbench::default(),
            guidance: None,
            mcp_inspection: None,
            conversations: None,
            project_model: crate::project_model::ProjectModelState::default(),
            #[cfg(feature = "extension-modules")]
            modules: extension_modules::ModuleState::default(),
            workspace_session: crate::workspace_session::WorkspaceSession::default(),
            subjects: crate::subjects::Subjects::default(),
            breakpoints: crate::breakpoints::BreakpointStore::new(&paths),
            icon_images: crate::icon_images::IconImages::new(Arc::clone(&waker)),
            pictures: pictures::Pictures::new(Arc::clone(&waker)),
            regex_play: regex_play::RegexPlay::default(),
            binary_explorer: binary_explorer::Exploring::default(),
            memory_layout: memory_layout::Laying::default(),
            crash_lab: crash_lab::Lab::default(),
            code_health: code_health::Overview::default(),
            documentation_checks: documentation_checks::Checking::default(),
            css_explorer: stylesheets::Exploring::default(),
            accessibility: accessibility::Lens::default(),
            gherkin: gherkin::Gherkin::default(),
            localization: localization::Localization::default(),
            migrations: migrations::Migrations::at(
                (options.toolchain_host.as_ref())
                    .map_or_else(dirs::home_dir, |host| host.home.clone()),
            ),
            hex_view: hex_view::HexView::default(),
            json_schemas: json_schema::JsonSchemas::default(),
            clipboard_history: clipboard_history::ClipboardHistory::default(),
            scratchpads: scratchpads::Scratchpads::default(),
            smart_paste: smart_paste::SmartPaste::default(),
            schedules: schedules::Schedules::default(),
            api: api_contracts::ApiContracts::default(),
            graphs: architecture_graphs::Graphs::default(),
            injection: injection::Injecting::default(),
            components: components::Exploring::default(),
            test_lab: false,
            snapshots: snapshots::Snapshots::default(),
            build_reports: build_reports::Detective::default(),
            generated_code: generated_code::Generated::default(),
            data_tools: data_tools::DataTools::default(),
            ignore_files: ignore_files::IgnoreFiles::default(),
            image_files: false,
            font_files: false,
            file_templates: file_templates::FileTemplates::default(),
            tables: tables::Tables::default(),
            bookmarks: bookmarks::Bookmarks::default(),
            appearance: crate::appearance::Appearance::new(
                settings.appearance.clone(),
                &base_languages,
            ),
            artifacts: crate::artifacts::ArtifactState::new(paths.cache_base(), over_agents()),
            tools: tool_discovery::ToolDiscovery::new(
                Arc::clone(&waker),
                options.toolchain_host.clone(),
                managed_layout.clone(),
            ),
            managed: toolchain_install::ManagedState::new(
                &paths.dir,
                managed_layout,
                relocation,
                options.managed_toolchains.clone(),
            ),
            waker,
            tasks: tasks::TaskState::new(options.tasks, over_agents()),
            terminals: terminals::TerminalState::default(),
            debug: debug::DebugState::new(options.debug, over_agents()),
            prediction: prediction::PredictionState::new(options.prediction),
            exclusions: crate::exclusions::Exclusions::new(
                crate::workspace::DEFAULT_EXCLUDED_DIRS
                    .iter()
                    .map(|s| (*s).to_owned())
                    .chain(profile.workspace.excluded_dirs.iter().cloned()),
                vcs.ignore_rules(),
            ),
            vcs,
            jobs: HashMap::new(),
            resave: HashSet::new(),
            invalidations: Default::default(),
            access: Default::default(),
            paths,
            associations: crate::config::Associations::new(&settings.files),
            settings,
            profiles,
            profile,
            languages: base_languages.clone(),
            base_languages,
            providers,
            server_overrides: options.server_overrides,
            server_extensions: options.server_extensions,
            projects: ProjectsState::NotRequested,
            stale_projects: None,
            discovery: None,
            providers_generation: 0,
            snapshot_limits: options.snapshot_limits,
            settings_contributions: Vec::new(),
            capability_states: Vec::new(),
            extensions,
            themes: Vec::new(),
            theme: theme::builtin_dark(),
            decorations: crate::decorations::Decorations::new(
                options.decoration_providers.clone(),
                options.line_providers.clone(),
            ),
            commands: CommandRegistry::with_builtins(),
            trust,
            roots: Vec::new(),
            next_root: 0,
            definition: None,
            roots_generation: 0,
            root_requests: roots::RootRequests::default(),
            max_document_bytes: ide_text::MAX_DOCUMENT_BYTES,
            documents: BTreeMap::new(),
            next_document: 0,
            reported_failures: HashSet::new(),
            semantic: SemanticState::default(),
            permission_epoch: 0,
            workspace_epoch: 0,
            analysis_leases: Default::default(),
            extension_packages: Default::default(),
            extension_suggestions: Default::default(),
            next_tag: 0,
            notices,
            editorconfigs: std::sync::Mutex::default(),
            journal: transaction::Journal::default(),
            next_untitled: 0,
            recovery,
            search: search::SearchStateHolder::default(),
            keymap: crate::keybindings::Keymap::default(),
            agent_scans: AgentScans::default(),
        };
        let registering = Instant::now();
        ide.rebuild_contributions();
        ide.extensions.time_activations(registering.elapsed());
        // What is off in the settings has no inspectors from the start.
        ide.artifacts_follow_extensions();
        // A Git extension disabled in settings leaves its provider out
        // before anything looks for repositories (EM-009).
        ide.vcs_bind_providers();
        // Model provider kinds of disabled extensions are off (EM-011).
        ide.ai_bind_model_providers();
        ide.ai_follow_enablement();
        ide.ai_workbench_sync();
        ide.markers_sync();
        ide.api_contracts_sync();
        ide.architecture_sync();
        ide.injection_sync();
        ide.components_sync();
        ide.test_lab_sync();
        ide.snapshots_sync();
        ide.build_detective_sync();
        ide.generated_code_sync();
        ide.data_tools_sync();
        ide.regex_play_sync();
        ide.binary_explorer_sync();
        ide.memory_layout_sync();
        ide.crash_lab_sync();
        ide.code_health_sync();
        ide.documentation_checks_sync();
        ide.css_explorer_sync();
        ide.accessibility_sync();
        ide.gherkin_sync();
        ide.localization_sync();
        ide.migrations_sync();
        ide.hex_view_sync();
        ide.json_schema_sync();
        ide.schedules_sync();
        ide.smart_paste_sync();
        ide.scratchpads_sync();
        ide.clipboard_history_sync();
        ide.ignore_files_sync();
        ide.image_files_sync();
        ide.font_files_sync();
        ide.file_templates_sync();
        ide.tables_sync();
        ide.bookmarks_sync();
        ide.services_follow_extensions();
        ide.scan_interrupted_changes();
        ide
    }

    // ---- accessors ----------------------------------------------------------

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn config_paths(&self) -> &ConfigPaths {
        &self.paths
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    pub fn profiles(&self) -> &[Profile] {
        &self.profiles
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    pub fn themes(&self) -> &[Theme] {
        &self.themes
    }

    pub fn commands(&self) -> &CommandRegistry {
        &self.commands
    }

    pub fn extensions(&self) -> &ExtensionRegistry {
        &self.extensions
    }

    pub fn languages(&self) -> &LanguageRegistry {
        &self.languages
    }

    /// Bumped on every trust, permission or workspace change.
    pub fn permission_epoch(&self) -> u64 {
        self.permission_epoch
    }

    /// Whether AI is configured and switched on.
    pub fn ai_enabled(&self) -> bool {
        self.settings.ai.is_some() && self.sorite_ai_enabled()
    }

    /// Turn AI on or off globally and remember the choice: the enablement
    /// of the Sorite AI extension (EM-011). Turning it off ends every run
    /// and agent session; conversations, settings and keys are kept.
    pub fn set_ai_enabled(&mut self, enabled: bool) {
        if self.sorite_ai_enabled() != enabled
            && let Err(err) = self.set_extension_enabled(crate::ai_providers::SORITE_AI, enabled)
        {
            self.notices.push(Notice::Error(err));
        }
        self.ai_workbench_sync();
    }

    /// AI just went off: live runs, external agents and agent sessions end
    /// with the reason.
    pub(crate) fn ai_turned_off(&mut self) {
        // Live agent runs end; their conversations record why before the
        // store closes.
        if let Some(ai) = self.ai.as_deref_mut() {
            ai.queue_run_endings(Some("AI was turned off"));
            ai.agent_runs_cancel_all("AI was turned off");
        }
        // External agents (P4-034A) end with it.
        if self.ai.is_some() {
            self.with_ai(|ai, ide| ai.external_cancel_all(ide, "AI was turned off"));
        }
        self.write_run_endings();
        self.end_agent_sessions(crate::agent_sessions::EndReason::Revoked(
            crate::agent_sessions::Revocation::AiDisabled,
        ));
        self.agent_tools_sync();
    }

    pub fn providers(&self) -> &ProviderRegistry {
        &self.providers
    }

    /// Project discovery state for the open workspace.
    pub fn projects(&self) -> &ProjectsState {
        &self.projects
    }

    /// Start project discovery if it has not run for the current workspace
    /// and providers. Reads file names (and small manifests) on a
    /// background worker; never runs project code or starts a service.
    pub fn request_projects(&mut self) -> Result<(), Busy> {
        if !matches!(
            self.projects,
            ProjectsState::NotRequested | ProjectsState::Failed(_)
        ) {
            return Ok(());
        }
        if self.roots.is_empty() {
            return Ok(());
        }
        let cancel = CancelToken::new();
        let job = Job::Discover {
            roots: self.discovery_roots(),
            limits: self.snapshot_limits.clone(),
            providers: self.active_providers(ProviderRole::Project),
            task_providers: self.task_providers(),
            cancel: cancel.clone(),
        };
        let began = watch::file_time();
        let id = self.background.submit(job)?;
        self.watch.discovery_began = Some(began);
        self.jobs.insert(
            id,
            PendingJob::Discover {
                epoch: self.roots_generation,
                providers: self.providers_generation,
            },
        );
        self.discovery = Some((id, cancel));
        self.projects = ProjectsState::Discovering;
        self.mark(crate::invalidations::Invalidation::Tasks);
        match self.stale_projects {
            Some(_) => self.project_model_is(crate::project_model::Freshness::Stale),
            None => self.project_model_rebuild(),
        }
        Ok(())
    }

    /// The folder to open for `file`: the nearest ancestor with a project
    /// marker from an active provider (or a generic marker such as `.git`),
    /// else the file's folder. Checks at most a few folders.
    pub fn project_root_for(&self, file: &Path) -> PathBuf {
        let mut markers: Vec<RootMarker> = self
            .providers
            .iter()
            .filter(|p| p.roles().is_empty())
            .flat_map(|p| p.root_markers().iter().copied())
            .collect();
        for provider in self.active_providers(ProviderRole::Project) {
            markers.extend(provider.root_markers().iter().copied());
        }
        ide_languages::provider::project_root_for(
            file,
            &markers,
            ROOT_SEARCH_DEPTH,
            ROOT_SEARCH_ENTRIES,
        )
    }

    /// Providers that active languages use for `role`, without duplicates.
    pub fn active_providers(&self, role: ProviderRole) -> Vec<Arc<dyn LanguageProvider>> {
        let mut seen = BTreeSet::new();
        self.languages
            .iter()
            .filter_map(|l| l.providers.get(role))
            .filter(|id| seen.insert((*id).clone()))
            .filter_map(|id| self.providers.get(id).cloned())
            .collect()
    }

    /// The task provider of each active language.
    pub(crate) fn task_providers(&self) -> Vec<(LanguageId, Arc<dyn LanguageProvider>)> {
        self.languages
            .iter()
            .filter_map(|l| {
                let id = l.providers.get(ProviderRole::Tasks)?;
                Some((l.id.clone(), self.providers.get(id)?.clone()))
            })
            .collect()
    }

    fn cancel_discovery(&mut self) {
        self.stop_discovery();
        self.project_model_rebuild();
    }

    /// Stop discovery and forget its report, leaving the model alone.
    fn stop_discovery(&mut self) {
        if let Some((job, cancel)) = self.discovery.take() {
            cancel.cancel();
            self.background.cancel(job);
            self.jobs.remove(&job);
        }
        self.projects = ProjectsState::NotRequested;
        self.stale_projects = None;
        self.mark(crate::invalidations::Invalidation::Tasks);
    }

    /// Manifests changed: discover again when asked, keeping the current
    /// report for choosing projects until the new one arrives.
    pub(crate) fn rediscover_projects(&mut self) {
        let previous = std::mem::take(&mut self.projects);
        let stale = self.stale_projects.take();
        self.stop_discovery();
        self.stale_projects = match previous {
            ProjectsState::Ready(report) => Some(report),
            // A manifest changed again before the last search was over: the
            // report from before both is still the best there is.
            _ => stale,
        };
        match self.stale_projects {
            Some(_) => self.project_model_is(crate::project_model::Freshness::Stale),
            None => self.project_model_rebuild(),
        }
    }

    /// What a watcher notice about a project file does.
    #[cfg(any(test, feature = "testing"))]
    pub fn drop_project_discovery_for_test(&mut self) {
        self.rediscover_projects();
    }

    /// The current project report, or the previous one while discovery
    /// re-runs after a manifest change.
    pub(crate) fn current_or_stale_projects(&self) -> Option<&DiscoveryReport> {
        match &self.projects {
            ProjectsState::Ready(report) => Some(report),
            _ => self.stale_projects.as_ref(),
        }
    }

    /// The primary (first) root. Single-folder callers, such as the egui
    /// fallback, use it; multi-root aware code uses [`Ide::roots`] and
    /// [`Ide::owner_root`].
    pub fn workspace(&self) -> Option<&Workspace> {
        self.roots.first()
    }

    /// Mutable access to the primary root, for expanding its file tree.
    pub fn workspace_mut(&mut self) -> Option<&mut Workspace> {
        self.roots.first_mut()
    }

    pub fn document(&self, id: DocumentId) -> Option<&OpenDocument> {
        self.documents.get(&id)
    }

    pub fn documents(&self) -> impl Iterator<Item = &OpenDocument> {
        self.documents.values()
    }

    /// Task runs starting, running or cancelling (competing work for the
    /// indexing governor).
    pub(crate) fn running_task_count(&self) -> usize {
        self.tasks.running()
    }

    pub fn has_unsaved_documents(&self) -> bool {
        self.documents.values().any(OpenDocument::is_dirty)
    }

    pub fn service_statuses(&self) -> Vec<ide_languages::lsp::ServiceStatus> {
        self.services.statuses()
    }

    pub fn service_pids(&self) -> Vec<u32> {
        self.services.pids()
    }

    /// The folder the document's language server is rooted at, once the
    /// document is attached to one.
    pub fn service_root_of(&self, id: DocumentId) -> Option<&Path> {
        self.documents
            .get(&id)?
            .service
            .as_ref()
            .map(|k| k.root.as_path())
    }

    pub fn services_spawned(&self) -> u64 {
        self.services.spawn_count()
    }

    /// Headers of the registered language providers.
    pub(crate) fn language_provider_headers(&self) -> Vec<ide_contracts::wire::ProviderHeader> {
        self.providers.headers()
    }

    /// Notices produced outside `poll` (startup, command errors).
    pub fn take_notices(&mut self) -> Vec<Notice> {
        let notices = std::mem::take(&mut self.notices);
        for notice in &notices {
            self.log_notice(notice);
        }
        notices
    }

    // ---- workspace ------------------------------------------------------------

    /// Open a folder. Closes all (clean) documents of the previous workspace;
    /// refuses if any document has unsaved changes.
    pub fn open_workspace(&mut self, path: &Path) -> Result<(), OpenWorkspaceError> {
        if self.has_unsaved_documents() {
            return Err(OpenWorkspaceError::UnsavedDocuments);
        }
        // Decisions another running instance saved since this one started.
        self.trust.refresh();
        let trust = &self.trust;
        let mut workspace = Workspace::open(
            path,
            |root| trust.state(root),
            &self.profile.workspace.excluded_dirs,
        )?;
        workspace.tree.set_exclusions(self.exclusions.clone());
        workspace.tree.remark_ignored();
        // Everything of the old workspace stops; a root request still
        // resolving for it is dropped when it finishes (epoch).
        self.close_workspace_state("another folder was opened");
        self.workspace_epoch += 1;
        self.mark(crate::invalidations::Invalidation::Roots);
        log::info!(
            "opened workspace {} ({:?})",
            workspace.root().display(),
            workspace.trust()
        );
        self.adopt_root(&mut workspace, None);
        self.roots.push(workspace);
        self.roots_changed();
        self.scan_recovery();
        // A list that cannot be written is shown on the welcome page; it
        // never stops a folder from opening.
        if let Some(root) = self.roots.last().map(|r| r.root().to_path_buf()) {
            let _ = self.remember_recent_project(&root);
        }
        Ok(())
    }

    /// How `permission` resolves for the open workspace (explicit,
    /// inherited or default), for display.
    pub fn workspace_permission(&self, permission: Permission) -> Option<Resolved> {
        let workspace = self.roots.first()?;
        Some(self.trust.resolve(workspace.root(), permission))
    }

    /// Why trust settings are unusable, if they are.
    pub fn trust_unavailable_reason(&self) -> Option<&str> {
        self.trust.unavailable_reason()
    }

    /// Authorise work that needs `permission` in the primary root. Check
    /// the returned token again with [`Ide::is_authorized`] before applying
    /// results; a change to that root's permissions or removing it
    /// invalidates it. Work with a known location uses
    /// [`Ide::authorize_in`] or [`Ide::authorize_scope`], which use the
    /// root that owns it.
    pub fn authorize(&self, permission: Permission) -> Result<Authorization, String> {
        let workspace = self.roots.first().ok_or("no workspace is open")?;
        self.authorize_in(permission, workspace.root())
    }

    /// Authorise `permission` for work whose actual scope is `scope` (a
    /// service root, task working folder, program or debug folder inside
    /// the open workspace). Besides the workspace root, the nearest
    /// decision for `scope` must allow it and no folder below `scope` may
    /// be explicitly denied (see [`crate::trust::ScopeCheck`]).
    pub fn authorize_scope(
        &self,
        permission: Permission,
        scope: &Path,
    ) -> Result<Authorization, String> {
        self.access_view().scope(permission, scope)
    }

    /// Decisions for `permission` around the open workspace, for checks
    /// off the UI thread and per path.
    pub(crate) fn scope_check(&self, permission: Permission) -> Option<crate::trust::ScopeCheck> {
        let workspace = self.roots.first()?;
        Some(self.trust.scope_check(workspace.root(), permission))
    }

    /// Grant or revoke trust (workspace execution) for the open folder.
    ///
    /// A grant is saved before it takes effect. A revocation takes effect
    /// immediately, cancelling dependent work, even if saving it fails; the
    /// error then says it will not survive a restart.
    pub fn set_workspace_trust(&mut self, trusted: bool) -> Result<(), String> {
        self.set_workspace_permission(Permission::WorkspaceExecution, trusted)
    }

    /// Allow or deny sending this folder's content to external services.
    pub fn set_workspace_sharing(&mut self, allowed: bool) -> Result<(), String> {
        self.set_workspace_permission(Permission::ExternalSharing, allowed)
    }

    fn set_workspace_permission(
        &mut self,
        permission: Permission,
        granted: bool,
    ) -> Result<(), String> {
        let Some(workspace) = self.roots.first() else {
            return Err("no workspace is open".into());
        };
        let root = workspace.root().to_path_buf();
        self.set_permission_at(&root, permission, granted)
    }

    /// Grant or revoke `permission` for exactly the folder `root`.
    pub(super) fn set_permission_at(
        &mut self,
        root: &Path,
        permission: Permission,
        granted: bool,
    ) -> Result<(), String> {
        let root = root.to_path_buf();
        let result = if granted {
            self.trust.grant(&root, permission)
        } else {
            self.trust.deny(&root, permission)
        };
        // Any change (even a failed revoke, which still applies) invalidates
        // earlier authorisations of every root it can affect.
        self.bump_root_epochs(&root);
        // Scans started under the old decision stop now rather than at
        // their deadline; their results would be refused anyway.
        self.cancel_agent_scans();
        // Agent sessions bound to the old epoch end (sharing as well as
        // trust: the charter was approved under both).
        self.agent_sessions_check_roots();
        if !granted {
            // A file opened for analysis was opened under both permissions.
            self.analysis_end_paths(
                |p| p.starts_with(&root),
                "a permission of its folder was withdrawn",
            );
        }
        let persisted = result.map_err(|err| {
            if granted {
                format!("{err}; {} was not granted", permission.label())
            } else {
                format!(
                    "{err}; {} is off for now but will be back after a restart unless the trust file is fixed",
                    permission.label()
                )
            }
        });
        if permission == Permission::WorkspaceExecution {
            self.apply_execution_trust();
        }
        persisted
    }

    // ---- documents ------------------------------------------------------------

    /// Open a file, or return the existing document for it. Reads on the
    /// calling thread; the UI uses [`Ide::open_file_async`].
    pub fn open_file(&mut self, path: &Path) -> Result<DocumentId, OpenError> {
        self.target_ready(path).map_err(|error| OpenError::Target {
            path: path.to_path_buf(),
            error,
        })?;
        let canonical = crate::workspace::canonicalize(path).map_err(|err| OpenError::Io {
            path: path.to_path_buf(),
            message: err.to_string(),
        })?;
        if let Some(id) = self.open_document_id(&canonical) {
            self.analysis_adopt(id);
            return Ok(id);
        }
        let (text, fingerprint) = read_document(&canonical, self.max_document_bytes)?;
        Ok(self.insert_document(canonical, text, Some(fingerprint)))
    }

    /// Open a file without blocking: canonicalising, reading and decoding
    /// happen on a background thread, and [`IdeEvent::Navigate`] (or an
    /// error notice) arrives through [`Ide::poll`].
    /// Whether a background open of `path` (as passed to
    /// [`Ide::open_file_async`]) is still running.
    pub fn is_opening(&self, path: &Path) -> bool {
        self.jobs
            .values()
            .any(|job| matches!(job, PendingJob::Open { path: p, .. } if p == path))
    }

    pub fn open_file_async(&mut self, path: &Path) -> Result<OpenRequest, Busy> {
        if let Some(id) = self.open_document_id(path) {
            self.analysis_adopt(id);
            return Ok(OpenRequest::Existing(id));
        }
        self.start_open(path, None)?;
        Ok(OpenRequest::Started)
    }

    fn open_document_id(&self, path: &Path) -> Option<DocumentId> {
        self.documents
            .values()
            .find(|d| d.path == path)
            .map(|d| d.id)
    }

    fn start_open(&mut self, path: &Path, reveal: Option<Utf16Position>) -> Result<(), Busy> {
        if let Err(error) = self.target_ready(path) {
            self.notices
                .push(Notice::Error(format!("{}: {error}", path.display())));
            return Ok(());
        }
        let id = self.background.submit(Job::Open {
            path: path.to_path_buf(),
            limit: self.max_document_bytes,
        })?;
        self.jobs.insert(
            id,
            PendingJob::Open {
                epoch: self.workspace_epoch,
                path: path.to_path_buf(),
                reveal,
            },
        );
        Ok(())
    }

    /// The language of `path`: an explicit `[files] associations` entry
    /// first, then the registry's name, convention and extension rules,
    /// then (for unknown names) a bounded look at the start of `text`.
    pub fn detect_language(
        &self,
        path: &Path,
        text: Option<&ide_text::Document>,
    ) -> &LanguageDefinition {
        if let Some(language) = self
            .associations
            .language_for(path)
            .and_then(|id| self.languages.get(&LanguageId::new(id)))
        {
            return language;
        }
        match text {
            Some(text) => {
                let end = text.len_bytes().min(ide_languages::formats::SNIFF_BYTES);
                let rope = text.rope();
                let chars = rope.byte_to_char(end);
                let head = rope.slice(..chars).to_string();
                self.languages.detect_with_head(path, &head)
            }
            None => self.languages.detect(path),
        }
    }

    /// Register a loaded document (the owner commit), then start syntax and
    /// language-service work for it.
    fn insert_document(
        &mut self,
        canonical: PathBuf,
        text: ide_text::Document,
        fingerprint: Option<Fingerprint>,
    ) -> DocumentId {
        self.insert_document_for(canonical, text, fingerprint, true)
    }

    /// A document an analysis lease opens (P4-034B): the same document,
    /// without what is for a person opening a file.
    fn insert_analysis_document(
        &mut self,
        canonical: PathBuf,
        text: ide_text::Document,
        fingerprint: Fingerprint,
    ) -> DocumentId {
        self.insert_document_for(canonical, text, Some(fingerprint), false)
    }

    /// What a person's open adds to a document: a warning about mixed line
    /// endings, and a restore point for what was on disk before any edit.
    fn document_opened_by_person(&mut self, id: DocumentId) {
        let Some(document) = self.documents.get(&id) else {
            return;
        };
        if document.text.had_mixed_line_endings() {
            self.notices.push(Notice::Warning(format!(
                "{} has mixed line endings; saving will normalise them to {}",
                document.file_name(),
                document.text.line_ending().label()
            )));
        }
        // Text someone already changed is not what was on disk.
        if document.fingerprint.is_some() && !document.is_dirty() {
            self.history_capture_document(id, "Opened");
        }
    }

    fn insert_document_for(
        &mut self,
        canonical: PathBuf,
        text: ide_text::Document,
        fingerprint: Option<Fingerprint>,
        person: bool,
    ) -> DocumentId {
        let mut language = self.detect_language(&canonical, Some(&text)).clone();
        // Opening a document of a language wakes the extensions waiting
        // for it (PF-013), before the document picks its providers.
        if self.activate_extensions(
            &ide_extensions::ActivationEvent::Language(language.id.as_str().to_owned()),
            None,
        ) {
            language = self.detect_language(&canonical, Some(&text)).clone();
        }
        self.next_document += 1;
        let id = DocumentId(self.next_document);
        let text_revision = text.revision();
        let mut document = OpenDocument {
            id,
            uri: path_to_uri(&canonical),
            path: canonical,
            language: language.id.clone(),
            text,
            selection: Selection::default(),
            secondary_selections: Vec::new(),
            preferred_column: None,
            syntax: None,
            structured: None,
            diagnostics: Vec::new(),
            inactive: Vec::new(),
            diagnostics_freshness: DiagnosticsFreshness::None,
            lsp_base: 0,
            service: None,
            unloaded: None,
            reclaimed: false,
            fingerprint,
            disk_state: DiskState::InSync,
            external: None,
            acknowledged: None,
            untitled: false,
            feed: replica::ChangeFeed::new(text_revision),
            detected_indent: None,
        };
        document.detected_indent = crate::documents::detect_indent_of(&document.text);
        let grammar = language.grammar;
        self.documents.insert(id, document);
        self.debug_document_touched();
        self.reconcile_watches();
        if person {
            self.document_opened_by_person(id);
        }
        self.start_syntax(id, grammar);
        self.attach_service(id);
        id
    }

    /// Register an empty buffer for a file that does not exist yet. Saving
    /// creates it and refuses to overwrite a file created meanwhile.
    fn insert_new_file(&mut self, path: PathBuf) -> DocumentId {
        self.insert_document(path, ide_text::Document::new(), None)
    }

    /// A new, empty, untitled document. It must be saved with
    /// [`save_as`](Self::save_as).
    pub fn new_untitled(&mut self) -> DocumentId {
        self.next_untitled += 1;
        let name = PathBuf::from(format!("Untitled-{}", self.next_untitled));
        let id = self.insert_new_file(name);
        if let Some(doc) = self.documents.get_mut(&id) {
            doc.untitled = true;
        }
        id
    }

    /// An untitled document that starts with `text`. It counts as unchanged
    /// until the person edits it.
    pub(crate) fn new_untitled_with(&mut self, text: &str) -> DocumentId {
        self.next_untitled += 1;
        let name = PathBuf::from(format!("Untitled-{}", self.next_untitled));
        let id = self.insert_document(name, ide_text::Document::from_text(text), None);
        if let Some(doc) = self.documents.get_mut(&id) {
            doc.untitled = true;
        }
        id
    }

    /// Like [`Self::new_untitled_with`], in the language of files that end
    /// with `.extension`.
    pub(crate) fn new_untitled_as(&mut self, text: &str, extension: &str) -> DocumentId {
        self.next_untitled += 1;
        let name = PathBuf::from(format!("Untitled-{}.{extension}", self.next_untitled));
        let id = self.insert_document(name, ide_text::Document::from_text(text), None);
        if let Some(doc) = self.documents.get_mut(&id) {
            doc.untitled = true;
        }
        id
    }

    /// The syntax trees of the open documents, for work on other threads.
    pub(crate) fn syntax_trees(&self) -> ide_languages::syntax_service::SyntaxTrees {
        self.syntax.trees()
    }

    /// Hand a document to the syntax worker (or stop if it has no grammar).
    fn start_syntax(&mut self, id: DocumentId, grammar: Option<GrammarId>) {
        self.start_structured(id);
        self.syntax.close(id.0);
        self.analysis.embedded.forget(id);
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        doc.syntax = None;
        let Some(grammar) = grammar.filter(|_| self.syntax.is_available()) else {
            return;
        };
        let revision = doc.revision().0;
        doc.syntax = Some(SyntaxState::new(grammar, revision));
        // Start with the top of the file; the editor asks for what it shows.
        let window = 0..doc.text.len_bytes().min(INITIAL_SYNTAX_WINDOW);
        self.syntax
            .open(id.0, grammar, revision, doc.text.rope().clone(), window);
    }

    /// Close a document. Refuses to discard unsaved changes unless `force`.
    pub fn close_document(&mut self, id: DocumentId, force: bool) -> Result<(), CloseError> {
        let Some(doc) = self.documents.get(&id) else {
            return Ok(());
        };
        if doc.is_dirty() && !force {
            let name = doc.file_name();
            // A scratch saves itself. What cannot be saved is asked about.
            if !self.is_scratch(id) || self.settle_scratch(id).is_err() {
                return Err(CloseError::Unsaved(name));
            }
        }
        self.recovery_remove(id);
        let doc = self.documents.remove(&id).expect("checked above");
        self.pictures.closed(id);
        self.decorations.document_closed(id.0);
        self.debug_document_touched();
        if !doc.diagnostics.is_empty() || self.semantic.diagnostics.has_files() {
            self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
        }
        self.journal.forget(id);
        if let (Some(key), Some(uri)) = (&doc.service, &doc.uri) {
            self.services.close_document(key, uri);
        }
        self.syntax.close(id.0);
        self.supporting.structured.close(id.0);
        self.forget_editorconfig(id);
        self.resave.remove(&id);
        self.semantics_document_changed(id, true);
        self.cancel_jobs(|job| job.document() == Some(id));
        self.analysis_document_closed(id);
        // Every close (the person's, a deleted file, a removed folder)
        // comes through here.
        self.mark(crate::invalidations::Invalidation::DocumentClosed {
            doc: crate::invalidations::document(id),
        });
        Ok(())
    }

    /// Apply an editing command at the document's selections: the primary
    /// and every secondary (multi-cursor), as one undo step. Ranges that
    /// share text act once, and carets that meet become one.
    pub fn edit(&mut self, id: DocumentId, command: EditCommand) {
        if !self.documents.contains_key(&id) {
            return;
        }
        if self.is_read_only(id) {
            // Every edit command changes text; a dependency's source is
            // never changed here (P4-012).
            return;
        }
        if matches!(
            command,
            EditCommand::Type(_)
                | EditCommand::Backspace
                | EditCommand::DeleteForward
                | EditCommand::DeleteWordBackward
        ) {
            // Background indexing yields to typing (P4-004).
            self.indexing_note_input(Instant::now());
        }
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        let mut selection = doc.selection;
        let mut options = self.settings.editor.edit_options();
        options.indent_unit = self.indent_unit_of(id);
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        let typed = match &command {
            EditCommand::Type(text) => Some(text.clone()),
            _ => None,
        };
        let deleted = matches!(
            command,
            EditCommand::Backspace | EditCommand::DeleteForward | EditCommand::DeleteWordBackward
        );
        let typing = typed.is_some() || deleted;
        // Every caret gets the same typing rules, as one undo step.
        let mut selections = SelectionSet::new(selection, doc.secondary_selections.clone());
        match doc
            .text
            .execute_each_with(&mut selections, command, options)
        {
            Ok(changes) => {
                selection = selections.primary;
                doc.selection = selection;
                doc.preferred_column = None;
                self.after_changes(id, &changes);
                self.set_secondary_selections(id, selections.secondary);
                if typing {
                    self.semantics_typed(id, typed.as_deref(), deleted);
                } else {
                    self.semantics_caret_moved(id);
                }
            }
            Err(err) => self
                .notices
                .push(Notice::Error(format!("edit rejected: {err}"))),
        }
    }

    /// Move the caret, and every further caret the same way (they have no
    /// remembered column of their own); carets that meet become one.
    pub fn move_caret(&mut self, id: DocumentId, movement: Movement, extend: bool) {
        self.caret_moved(id);
        if let Some(doc) = self.documents.get_mut(&id) {
            let mut preferred = doc.preferred_column;
            doc.selection =
                doc.text
                    .move_selection(doc.selection, movement, extend, &mut preferred);
            doc.preferred_column = preferred;
            if !doc.secondary_selections.is_empty() {
                let moved = doc
                    .secondary_selections
                    .iter()
                    .map(|s| doc.text.move_selection(*s, movement, extend, &mut None))
                    .collect();
                let set = SelectionSet::new(doc.selection, moved).normalized();
                doc.selection = set.primary;
                doc.secondary_selections = set.secondary;
            }
            doc.text.break_undo_group();
        }
    }

    /// Make `selection` the only selection.
    pub fn set_selection(&mut self, id: DocumentId, selection: Selection) {
        self.set_selections(id, selection.into());
    }

    /// Set every selection (multi-cursor): ranges are clamped to the text,
    /// and ranges that share text merge.
    pub fn set_selections(&mut self, id: DocumentId, selections: SelectionSet) {
        self.caret_moved(id);
        if let Some(doc) = self.documents.get_mut(&id) {
            let set = selections.clamped(doc.text.len_chars()).normalized();
            doc.selection = set.primary;
            doc.secondary_selections = set.secondary;
            doc.preferred_column = None;
            doc.text.break_undo_group();
        }
    }

    pub fn select_all(&mut self, id: DocumentId) {
        self.caret_moved(id);
        if let Some(doc) = self.documents.get_mut(&id) {
            doc.selection = Selection::new(0, doc.text.len_chars());
            doc.secondary_selections.clear();
        }
    }

    pub fn selected_text(&self, id: DocumentId) -> Option<String> {
        let doc = self.documents.get(&id)?;
        (!doc.selection.is_empty()).then(|| doc.text.slice_to_string(doc.selection.range()))
    }

    pub fn undo(&mut self, id: DocumentId) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        if let Some((changes, selection)) = doc.text.undo_set() {
            doc.selection = selection.primary;
            self.after_changes(id, &changes);
            self.set_secondary_selections(id, selection.secondary);
        }
    }

    pub fn redo(&mut self, id: DocumentId) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        if let Some((changes, selection)) = doc.text.redo_set() {
            doc.selection = selection.primary;
            self.after_changes(id, &changes);
            self.set_secondary_selections(id, selection.secondary);
        }
    }

    /// Set the further selections of a multi-cursor replica (after the
    /// edit that produced them, since every edit clears them).
    pub(crate) fn set_secondary_selections(&mut self, id: DocumentId, secondary: Vec<Selection>) {
        if let Some(doc) = self.documents.get_mut(&id) {
            let len = doc.text.len_chars();
            doc.secondary_selections = secondary.into_iter().map(|s| s.clamped(len)).collect();
        }
    }

    fn after_changes(&mut self, id: DocumentId, changes: &[AppliedChange]) {
        if changes.is_empty() {
            return;
        }
        // Any edit makes outstanding answers about this document stale.
        self.semantics_document_changed(id, false);
        self.debug_document_touched();
        self.bookmarks_follow(id, changes);
        if self.documents.get(&id).is_some_and(OpenDocument::is_dirty) {
            // An edit (a reload leaves it clean): the text is someone's.
            self.analysis_adopt(id);
        }
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        let revision = doc.revision().0;
        let first = changes.iter().map(|c| c.start_byte).min().unwrap_or(0);
        let first_line = doc
            .text
            .rope()
            .byte_to_line(first.min(doc.text.len_bytes()));
        self.decorations.edited(id.0, first_line, revision);
        if let Some(path) = self.documents.get(&id).map(|d| d.path.clone()) {
            self.tests_document_edited(&path);
            self.coverage_file_changed(&path);
            self.dependency_file_changed(&path, false);
        }
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        doc.secondary_selections.clear();
        doc.feed.record(changes, doc.revision());
        self.trim_replica_feeds();
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        if let Some(syntax) = &mut doc.syntax {
            // Never parses here: the worker gets a snapshot and the edits.
            let edits: Vec<SyntaxEdit> = changes.iter().map(SyntaxEdit::from).collect();
            if syntax.since.len() + edits.len() > MAX_MAPPED_EDITS {
                syntax.since.clear();
                syntax.since_overflow = true;
            } else if !syntax.since_overflow {
                syntax.since.extend(edits.iter().map(|e| (revision, *e)));
            }
            self.syntax.update(
                id.0,
                syntax.posted,
                revision,
                edits,
                doc.text.rope().clone(),
            );
            syntax.posted = revision;
        }
        if let Some(state) = &mut doc.structured {
            // Posted (with its schema decided again) at the next poll.
            self.supporting.structured_pending.insert(id);
            if doc.path.ends_with(ide_schemas::PROJECT_FILE) {
                // Every structured document decides its schema again.
                self.supporting.project_schemas_edited = true;
            }
            if let Some(lock) = state.lockfile.filter(|_| !state.warned) {
                state.warned = true;
                self.notices.push(Notice::Warning(format!(
                    "{} is generated by {}: edits here are overwritten the next time it runs. \
                     Change the project's manifest and run `{}` instead (Sorite never runs it for you).",
                    doc.file_name(),
                    lock.tool,
                    lock.regenerate
                )));
            }
        }
        let mut diagnostics_moved = false;
        match doc.diagnostics_freshness {
            // Unknown base text: clearing is the only safe mapping.
            DiagnosticsFreshness::Unversioned => {
                diagnostics_moved = !doc.diagnostics.is_empty();
                doc.diagnostics.clear();
                doc.diagnostics_freshness = DiagnosticsFreshness::None;
            }
            DiagnosticsFreshness::Versioned { version, .. } => {
                diagnostics_moved = !doc.diagnostics.is_empty();
                for change in changes {
                    doc.shift_diagnostics(change);
                }
                doc.diagnostics_freshness = DiagnosticsFreshness::Versioned {
                    version,
                    mapped: true,
                };
            }
            DiagnosticsFreshness::None => {}
        }
        if diagnostics_moved {
            self.invalidations
                .mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
        }
        if doc.service.is_some() && doc.checked_lsp_version().is_none() {
            // The LSP version would overflow `i32`: reopen at version 0.
            self.reopen_on_server(id);
            return;
        }
        if let (Some(key), Some(uri)) = (&doc.service, &doc.uri) {
            let version = doc.lsp_version();
            let text = &doc.text;
            if let Err(err) = self
                .services
                .change_document(key, uri, version, changes, || text.text())
            {
                log::warn!("could not send change to language server: {err}");
            }
        }
    }

    /// Close and reopen a document on its language server, restarting the
    /// LSP version at 0 for the current text.
    fn reopen_on_server(&mut self, id: DocumentId) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        if let (Some(key), Some(uri)) = (doc.service.take(), &doc.uri) {
            self.services.close_document(&key, uri);
        }
        doc.lsp_base = i64::try_from(doc.revision().0).unwrap_or(i64::MAX);
        doc.diagnostics.clear();
        doc.inactive.clear();
        doc.diagnostics_freshness = DiagnosticsFreshness::None;
        self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
        self.attach_service(id);
    }

    /// Test hook: pretend the document has been edited so often that its
    /// next LSP version would not fit an `i32`.
    #[doc(hidden)]
    pub fn exhaust_lsp_versions_for_test(&mut self, id: DocumentId) {
        if let Some(doc) = self.documents.get_mut(&id) {
            let revision = i64::try_from(doc.revision().0).unwrap_or(i64::MAX);
            doc.lsp_base = revision - i64::from(i32::MAX);
        }
    }

    fn caret_moved(&mut self, id: DocumentId) {
        self.semantics_caret_moved(id);
        // The active guide run follows the caret.
        let follows = self.documents.get(&id).is_some_and(|doc| {
            let language = doc.language.as_str();
            self.decorations.follows_caret(language, &|extension, key| {
                self.decoration_setting(extension, key, language)
            })
        });
        if follows {
            self.mark(crate::invalidations::Invalidation::Decorations {
                doc: Some(crate::invalidations::document(id)),
            });
        }
    }

    fn cancel_jobs(&mut self, matches: impl Fn(&PendingJob) -> bool) {
        let ids: Vec<JobId> = self
            .jobs
            .iter()
            .filter(|(_, job)| matches(job))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.background.cancel(id);
            self.jobs.remove(&id);
        }
    }

    /// Limit the size of files opened, reloaded or compared. Clamped to
    /// [`ide_text::MAX_DOCUMENT_BYTES`].
    pub fn set_max_document_bytes(&mut self, limit: usize) {
        self.max_document_bytes = limit.min(ide_text::MAX_DOCUMENT_BYTES);
    }

    /// Save a document. Refuses to overwrite a file whose content changed on
    /// disk unless the user acknowledged that exact version (see
    /// [`Ide::overwrite`] and [`Ide::keep_buffer_over_disk`]).
    pub fn save(&mut self, id: DocumentId) -> Result<(), SaveError> {
        if !self.is_saving(id) {
            self.apply_editorconfig_before_save(id);
        }
        self.save_as_it_is(id)
    }

    /// [`Ide::save`] of the text as the person wrote it.
    fn save_as_it_is(&mut self, id: DocumentId) -> Result<(), SaveError> {
        let Some(doc) = self.documents.get(&id) else {
            return Ok(());
        };
        if self.is_saving(id) {
            return Err(SaveError::InProgress {
                path: doc.path.clone(),
            });
        }
        if doc.untitled {
            return Err(SaveError::Unsafe {
                path: doc.path.clone(),
                reason: "it has no location yet; use Save As".into(),
            });
        }
        if self.source_origin(&doc.path).read_only() {
            return Err(SaveError::Unsafe {
                path: doc.path.clone(),
                reason: "it is a dependency's source outside the workspace (read-only)".into(),
            });
        }
        if let Err(error) = self.target_ready(&doc.path) {
            return Err(SaveError::Target {
                path: doc.path.clone(),
                error,
            });
        }
        let mut allowed = vec![
            doc.fingerprint
                .map_or(ExternalVersion::Missing, ExternalVersion::Present),
            // Recreating a deleted file cannot lose anyone's data.
            ExternalVersion::Missing,
        ];
        allowed.extend(doc.acknowledged);
        let path = doc.path.clone();
        let bytes = doc.text.to_bytes();
        let revision = doc.revision();
        let result = crate::fsio::save_checked(
            &path,
            &bytes,
            &allowed,
            self.max_document_bytes.max(bytes.len()),
            self.save_notes(),
        );
        let doc = self.documents.get_mut(&id).expect("checked above");
        match result {
            Ok(fingerprint) => {
                doc.fingerprint = Some(fingerprint);
                doc.disk_state = DiskState::InSync;
                doc.external = None;
                doc.acknowledged = None;
                if doc.revision() == revision {
                    doc.text.mark_saved();
                }
                if let (Some(key), Some(uri)) = (&doc.service, &doc.uri) {
                    self.services.save_document(key, uri);
                }
                self.debug_document_touched();
                if !self.documents[&id].is_dirty() {
                    self.history_capture_document(id, "Saved");
                }
                self.continuous_paths_changed(std::slice::from_ref(&path));
                Ok(())
            }
            Err(crate::fsio::WriteError::Conflict(external)) => {
                doc.acknowledged = None;
                doc.external = external;
                doc.disk_state = match external {
                    Some(ExternalVersion::Missing) => DiskState::DeletedOnDisk,
                    _ => DiskState::ModifiedOnDisk,
                };
                Err(SaveError::Conflict { path, external })
            }
            Err(crate::fsio::WriteError::Unsafe(reason)) => {
                doc.disk_state = DiskState::ReplacedOnDisk;
                Err(SaveError::Unsafe { path, reason })
            }
            Err(crate::fsio::WriteError::Io(err)) => Err(SaveError::Io {
                path,
                message: crate::fsio::describe(&err),
            }),
        }
    }

    /// Save on a background thread. The text is captured now (a cheap
    /// snapshot); edits made while the write is in flight keep the document
    /// dirty, and the recorded fingerprint is that of the bytes written.
    /// [`IdeEvent::Saved`] or [`IdeEvent::SaveFailed`] follows. Saving
    /// again while a save is in flight queues one more save.
    pub fn save_async(&mut self, id: DocumentId) -> Result<(), Busy> {
        let in_flight = self
            .jobs
            .values()
            .any(|j| matches!(j, PendingJob::Save { doc, .. } if *doc == id));
        if in_flight {
            self.resave.insert(id);
            return Ok(());
        }
        self.apply_editorconfig_before_save(id);
        self.save_as_it_is_async(id)
    }

    /// [`Ide::save_async`] of the text as the person wrote it.
    fn save_as_it_is_async(&mut self, id: DocumentId) -> Result<(), Busy> {
        let notes = self.save_notes().clone();
        let Some(doc) = self.documents.get_mut(&id) else {
            return Ok(());
        };
        if doc.untitled {
            self.notices.push(Notice::Warning(format!(
                "{} has no location yet; use Save As",
                doc.file_name()
            )));
            return Ok(());
        }
        let path = doc.path.clone();
        if let Err(error) = self.target_ready(&path) {
            self.pending_events.push(IdeEvent::SaveFailed {
                id,
                error: SaveError::Target { path, error },
            });
            return Ok(());
        }
        let Some(doc) = self.documents.get_mut(&id) else {
            return Ok(());
        };
        let mut allowed = vec![
            doc.fingerprint
                .map_or(ExternalVersion::Missing, ExternalVersion::Present),
            ExternalVersion::Missing,
        ];
        allowed.extend(doc.acknowledged);
        let snapshot = doc.text.snapshot();
        let job = Job::Save {
            path: doc.path.clone(),
            snapshot,
            allowed,
            limit: self.max_document_bytes,
            notes,
        };
        let path = doc.path.clone();
        let job = self.background.submit(job)?;
        let marker = self
            .documents
            .get_mut(&id)
            .expect("checked above")
            .text
            .begin_save();
        self.jobs.insert(
            job,
            PendingJob::Save {
                doc: id,
                marker,
                path,
            },
        );
        Ok(())
    }

    /// True while a background save of the document is in flight.
    pub fn is_saving(&self, id: DocumentId) -> bool {
        self.jobs.values().any(|j| match j {
            PendingJob::Save { doc, .. } => *doc == id,
            PendingJob::SaveSet(pending) => pending.documents().any(|d| d == id),
            _ => false,
        })
    }

    /// Save, replacing exactly the external version the user saw (for
    /// example the one reported by [`SaveError::Conflict`]). If the file
    /// changed again since, this is another conflict.
    pub fn overwrite(
        &mut self,
        id: DocumentId,
        external: ExternalVersion,
    ) -> Result<(), SaveError> {
        if let Some(doc) = self.documents.get_mut(&id) {
            doc.acknowledged = Some(external);
        }
        self.save(id)
    }

    /// Save the buffer to a new file and continue editing it there. The
    /// target must not exist yet; the original file is left untouched.
    pub fn save_as(&mut self, id: DocumentId, target: &Path) -> Result<(), SaveError> {
        let Some(doc) = self.documents.get(&id) else {
            return Ok(());
        };
        if self.is_saving(id) {
            return Err(SaveError::InProgress {
                path: doc.path.clone(),
            });
        }
        if let Err(error) = self.target_ready(target) {
            return Err(SaveError::Target {
                path: target.to_path_buf(),
                error,
            });
        }
        let unsafe_err = |reason: String| SaveError::Unsafe {
            path: target.to_path_buf(),
            reason,
        };
        let name = target
            .file_name()
            .ok_or_else(|| unsafe_err("no file name given".into()))?;
        let parent = match target.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        let parent = crate::workspace::canonicalize(parent).map_err(|err| SaveError::Io {
            path: target.to_path_buf(),
            message: crate::fsio::describe(&err),
        })?;
        let resolved = parent.join(name);
        let bytes = doc.text.to_bytes();
        let revision = doc.revision();
        let fingerprint = crate::fsio::save_checked(
            &resolved,
            &bytes,
            &[ExternalVersion::Missing],
            self.max_document_bytes.max(bytes.len()),
            self.save_notes(),
        )
        .map_err(|err| match err {
            crate::fsio::WriteError::Conflict(_) => {
                unsafe_err("a file with that name already exists".into())
            }
            crate::fsio::WriteError::Unsafe(reason) => unsafe_err(reason),
            crate::fsio::WriteError::Io(err) => SaveError::Io {
                path: resolved.clone(),
                message: crate::fsio::describe(&err),
            },
        })?;

        let doc = self.documents.get_mut(&id).expect("checked above");
        doc.untitled = false;
        doc.fingerprint = Some(fingerprint);
        doc.disk_state = DiskState::InSync;
        doc.external = None;
        doc.acknowledged = None;
        if doc.revision() == revision {
            doc.text.mark_saved();
        }
        self.relocate_document(id, resolved);
        self.debug_document_touched();
        Ok(())
    }

    /// Re-register a document under a new path (after Save As or a
    /// rename): language, language service and syntax follow the name.
    fn relocate_document(&mut self, id: DocumentId, path: PathBuf) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        if let (Some(key), Some(uri)) = (doc.service.take(), &doc.uri) {
            self.services.close_document(&key, uri);
        }
        let language = self
            .detect_language(&path, self.documents.get(&id).map(|d| &d.text))
            .clone();
        let doc = self.documents.get_mut(&id).expect("checked above");
        let language_changed = doc.language != language.id;
        if language_changed {
            doc.language = language.id.clone();
        }
        doc.uri = path_to_uri(&path);
        doc.path = path;
        doc.diagnostics.clear();
        doc.diagnostics_freshness = DiagnosticsFreshness::None;
        self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
        if language_changed {
            self.start_syntax(id, language.grammar);
        }
        self.attach_service(id);
        self.recovery_relocated(id);
    }

    /// Save every dirty document; returns the failures.
    pub fn save_all(&mut self) -> Vec<SaveError> {
        let dirty: Vec<_> = self
            .documents
            .values()
            .filter(|d| d.is_dirty())
            .map(|d| d.id)
            .collect();
        dirty
            .into_iter()
            .filter_map(|id| self.save(id).err())
            .collect()
    }

    /// The current file content, for comparing with the buffer. Uses the
    /// same bounded reader as open and reload.
    pub fn disk_text(&self, id: DocumentId) -> Result<String, OpenError> {
        let Some(doc) = self.documents.get(&id) else {
            return Ok(String::new());
        };
        let (text, _) = read_document(&doc.path, self.max_document_bytes)?;
        Ok(text.text())
    }

    /// Replace the buffer with the file on disk, discarding unsaved edits.
    /// On failure the buffer, history and dirty state are untouched. Reads
    /// on the calling thread; the UI uses [`Ide::reload_async`].
    pub fn reload(&mut self, id: DocumentId) -> Result<(), OpenError> {
        let Some(doc) = self.documents.get(&id) else {
            return Ok(());
        };
        self.target_ready(&doc.path)
            .map_err(|error| OpenError::Target {
                path: doc.path.clone(),
                error,
            })?;
        let (fresh, fingerprint) = read_document(&doc.path, self.max_document_bytes)?;
        self.apply_reload(id, fresh, fingerprint);
        Ok(())
    }

    /// Reload from disk on a background thread. The result is applied only
    /// if the buffer has not changed since; otherwise it is dropped and the
    /// user is told.
    pub fn reload_async(&mut self, id: DocumentId) -> Result<(), Busy> {
        self.start_reload(id, false)
    }

    fn start_reload(&mut self, id: DocumentId, automatic: bool) -> Result<(), Busy> {
        let Some(doc) = self.documents.get(&id) else {
            return Ok(());
        };
        if let Err(error) = self.target_ready(&doc.path) {
            if !automatic {
                self.notices
                    .push(Notice::Error(format!("{}: {error}", doc.path.display())));
            }
            return Ok(());
        }
        if self
            .jobs
            .values()
            .any(|j| matches!(j, PendingJob::Reload { doc, .. } if *doc == id))
        {
            return Ok(());
        }
        let limit = if self.is_analysis_only(id) {
            self.analysis_lease_limits().file_bytes
        } else {
            self.max_document_bytes
        };
        let job = self.background.submit(Job::Reload {
            path: doc.path.clone(),
            limit,
        })?;
        self.jobs.insert(
            job,
            PendingJob::Reload {
                doc: id,
                revision: doc.revision(),
                automatic,
            },
        );
        Ok(())
    }

    fn apply_reload(
        &mut self,
        id: DocumentId,
        fresh: ide_text::Document,
        fingerprint: Fingerprint,
    ) {
        if let Some(doc) = self.documents.get(&id) {
            let label = if doc.is_dirty() {
                "Unsaved changes replaced by reload"
            } else {
                "Before reload"
            };
            // Local history is for what people had open.
            if !self.is_analysis_only(id) {
                self.history_capture_document(id, label);
            }
        }
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        let change = doc.text.reload_from(fresh);
        doc.detected_indent = crate::documents::detect_indent_of(&doc.text);
        doc.fingerprint = Some(fingerprint);
        doc.disk_state = DiskState::InSync;
        doc.external = None;
        doc.acknowledged = None;
        doc.selection = doc.selection.clamped(doc.text.len_chars());
        doc.diagnostics.clear();
        doc.diagnostics_freshness = DiagnosticsFreshness::None;
        self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
        self.after_changes(id, &[change]);
    }

    /// Keep the buffer: the external version that was reported becomes the
    /// one the next save may overwrite. If that version could not be read,
    /// the next save reports a fresh conflict instead.
    pub fn keep_buffer_over_disk(&mut self, id: DocumentId) {
        if let Some(doc) = self.documents.get_mut(&id) {
            doc.acknowledged = doc.external.take();
            doc.disk_state = DiskState::InSync;
        }
    }

    /// The differing on-disk version last observed for a document.
    pub fn external_version(&self, id: DocumentId) -> Option<ExternalVersion> {
        self.documents.get(&id).and_then(|d| d.external)
    }

    /// Detect external modifications. Clean documents reload automatically;
    /// dirty ones are flagged and left untouched. Reads on the calling
    /// thread; the UI uses [`Ide::check_external_changes_async`].
    pub fn check_external_changes(&mut self) -> Vec<IdeEvent> {
        let events = self.external_change_events();
        self.log_notice_events(&events);
        events
    }

    fn external_change_events(&mut self) -> Vec<IdeEvent> {
        let mut events = Vec::new();
        let ids: Vec<_> = self.documents.keys().copied().collect();
        for id in ids {
            let doc = &self.documents[&id];
            let Some(known) = doc.fingerprint else {
                continue;
            };
            let probe = crate::background::probe_file(
                &doc.path,
                &known,
                acknowledged(doc.acknowledged),
                self.max_document_bytes,
            );
            self.apply_probe(id, probe, false, &mut events);
        }
        events
    }

    /// Start external-change checks on background threads. Documents with
    /// a save, reload or check in progress are skipped; results arrive
    /// through [`Ide::poll`].
    pub fn check_external_changes_async(&mut self) {
        self.markers_focus();
        let ids: HashSet<DocumentId> = self.documents.keys().copied().collect();
        self.check_documents_async(&ids);
        // Folders that are not watched (not expanded) may have changed too.
        self.vcs_mark_all_dirty();
    }

    /// [`Ide::check_external_changes_async`] for some documents (the
    /// watcher's changed files).
    pub(crate) fn check_documents_async(&mut self, ids: &HashSet<DocumentId>) {
        let busy: HashSet<DocumentId> = self
            .jobs
            .values()
            .filter_map(PendingJob::document)
            .collect();
        let mut ids: Vec<_> = ids.iter().copied().collect();
        ids.sort();
        for id in ids {
            let Some(doc) = self.documents.get(&id) else {
                continue;
            };
            let Some(known) = doc.fingerprint else {
                continue;
            };
            if busy.contains(&id) {
                continue;
            }
            let job = Job::Probe {
                path: doc.path.clone(),
                known,
                acknowledged: acknowledged(doc.acknowledged),
                limit: self.max_document_bytes,
            };
            match self.background.submit(job) {
                Ok(job) => {
                    self.jobs.insert(job, PendingJob::Probe { doc: id, known });
                }
                Err(_) => break, // busy: the next focus change checks again
            }
        }
    }

    fn apply_probe(
        &mut self,
        id: DocumentId,
        probe: Probe,
        background: bool,
        events: &mut Vec<IdeEvent>,
    ) {
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        if self.is_analysis_only(id) {
            let lost = match &probe {
                Probe::Deleted => Some("the file was deleted".to_owned()),
                Probe::Replaced => Some("the file was replaced by a link or folder".to_owned()),
                Probe::Modified(None) => Some("the file grew past the size limit".to_owned()),
                Probe::Inaccessible(why) => Some(format!("the file cannot be read ({why})")),
                Probe::Unchanged | Probe::Refreshed(_) | Probe::Modified(Some(_)) => None,
            };
            if let Some(why) = lost {
                return self.analysis_file_lost(id, &why);
            }
        }
        let name = doc.file_name();
        let dirty = doc.is_dirty();
        let previous = doc.disk_state;
        let doc = self.documents.get_mut(&id).expect("exists");
        let (state, external, message) = match probe {
            Probe::Unchanged => {
                if previous != DiskState::InSync && doc.acknowledged.is_none() {
                    doc.disk_state = DiskState::InSync;
                    doc.external = None;
                }
                return;
            }
            Probe::Refreshed(current) => {
                doc.fingerprint = Some(current);
                return;
            }
            Probe::Modified(Some(_)) if !dirty => {
                if background {
                    // The notice follows when the reload is applied.
                    if let Err(err) = self.start_reload(id, true) {
                        if let Some(doc) = self.documents.get_mut(&id) {
                            doc.disk_state = DiskState::ModifiedOnDisk;
                        }
                        events.push(IdeEvent::Notice(Notice::Warning(format!(
                            "{name} changed on disk: {err}"
                        ))));
                    }
                    return;
                }
                match self.reload(id) {
                    Ok(()) => events.push(IdeEvent::Notice(Notice::Info(format!(
                        "{name} changed on disk and was reloaded"
                    )))),
                    Err(err) => events.push(IdeEvent::Notice(Notice::Error(err.to_string()))),
                }
                return;
            }
            Probe::Modified(current) => (
                DiskState::ModifiedOnDisk,
                current.map(ExternalVersion::Present),
                format!(
                    "{name} changed on disk and has unsaved changes here; choose Reload, Compare or Keep mine"
                ),
            ),
            Probe::Deleted => (
                DiskState::DeletedOnDisk,
                Some(ExternalVersion::Missing),
                format!("{name} was deleted on disk; saving will recreate it"),
            ),
            Probe::Replaced => (
                DiskState::ReplacedOnDisk,
                None,
                format!(
                    "{name} was replaced by a link, folder or special file; saving there is refused, use Save As"
                ),
            ),
            Probe::Inaccessible(reason) => (
                DiskState::Inaccessible,
                None,
                format!("{name} can no longer be read ({reason})"),
            ),
        };
        if previous == state && doc.external == external {
            return; // already reported
        }
        doc.disk_state = state;
        doc.external = external;
        events.push(IdeEvent::Notice(Notice::Warning(message)));
    }

    // ---- language features --------------------------------------------------

    /// Syntax classes for `lines`, as char ranges. Never parses: returns
    /// the worker's latest highlights for this revision, or older ones
    /// shifted through the edits since (spans touching an edit are dropped),
    /// and asks the worker for this window if it is not covered.
    pub fn syntax_spans(
        &self,
        id: DocumentId,
        lines: Range<usize>,
    ) -> Vec<(Range<usize>, HighlightClass)> {
        let Some(doc) = self.documents.get(&id) else {
            return Vec::new();
        };
        let Some(syntax) = &doc.syntax else {
            return line_format_spans(doc, lines);
        };
        let text = &doc.text;
        let rope = text.rope();
        let start_byte = rope.line_to_byte(lines.start.min(text.len_lines()));
        let end_byte = rope.line_to_byte(lines.end.min(text.len_lines()));
        let revision = doc.revision().0;
        let covered = syntax.highlights.as_ref().is_some_and(|h| {
            h.revision == revision && h.window.start <= start_byte && h.window.end >= end_byte
        });
        if !covered && syntax.failed.is_none() {
            // Ask for the visible lines plus a screen either side.
            let margin = lines.end.saturating_sub(lines.start).max(1);
            let window_start = rope.line_to_byte(lines.start.saturating_sub(margin));
            let window_end =
                rope.line_to_byte(lines.end.saturating_add(margin).min(text.len_lines()));
            self.syntax.request_window(id.0, window_start..window_end);
        }
        let Some(highlights) = &syntax.highlights else {
            return Vec::new();
        };
        if highlights.revision != revision && syntax.since_overflow {
            return Vec::new(); // cannot be mapped safely: hide until fresh
        }
        let edits: Vec<&SyntaxEdit> = syntax
            .since
            .iter()
            .filter(|(r, _)| *r > highlights.revision)
            .map(|(_, e)| e)
            .collect();
        let map = |byte: usize| edits.iter().try_fold(byte, |b, e| e.map_byte(b));
        highlights
            .spans
            .iter()
            .filter_map(|span| {
                let start = map(span.bytes.start)?;
                let end = map(span.bytes.end)?;
                (start < end && end > start_byte && start < end_byte).then(|| {
                    let start = start.min(text.len_bytes());
                    let end = end.min(text.len_bytes());
                    (text.byte_to_char(start)..text.byte_to_char(end), span.class)
                })
            })
            .collect()
    }

    /// Duration of the worker's latest parse of a document (instrumentation).
    /// Ask the syntax worker for the folds its tree knows (runs of
    /// comments and imports, region markers) at the current revision;
    /// [`Self::syntax_folds`] has them after a later poll. Does nothing
    /// when they are current or already asked for, or the file has no
    /// grammar.
    pub fn request_syntax_folds(&mut self, id: DocumentId) {
        let Some(d) = self.documents.get_mut(&id) else {
            return;
        };
        let revision = d.revision().0;
        let Some(syntax) = d.syntax.as_mut().filter(|s| s.failed.is_none()) else {
            return;
        };
        if syntax
            .folds
            .as_ref()
            .is_some_and(|f| f.revision == revision)
            || syntax.folds_asked == Some(revision)
        {
            return;
        }
        syntax.folds_asked = Some(revision);
        self.syntax.request_folds(id.0, revision);
    }

    /// Ask the syntax worker for the block around the caret's line, for the
    /// guide drawn as active; later polls have it. Does nothing while no
    /// extension marks one, the file has no grammar, or the same was asked.
    pub fn request_caret_block(&mut self, id: DocumentId) {
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        let language = doc.language.as_str();
        if !doc.syntax.as_ref().is_some_and(|s| s.failed.is_none())
            || !self.decorations.follows_caret(language, &|extension, key| {
                self.decoration_setting(extension, key, language)
            })
        {
            return;
        }
        let input = self.scan_input(doc);
        let question = ide_languages::BlockQuestion {
            revision: input.revision,
            line: input.caret_line.unwrap_or(0),
            tab_size: input.tab_size,
        };
        if let Some(syntax) = self.documents.get_mut(&id).and_then(|d| d.syntax.as_mut())
            && syntax.block_asked != Some(question)
        {
            syntax.block_asked = Some(question);
            self.syntax.request_block(id.0, question);
        }
    }

    /// Whether the parser's answer for where the caret stands has come
    /// ([`Self::request_caret_block`]).
    pub fn caret_block_is_current(&self, id: DocumentId) -> bool {
        let Some(doc) = self.documents.get(&id) else {
            return false;
        };
        let input = self.scan_input(doc);
        doc.syntax
            .as_ref()
            .and_then(|s| s.block.as_ref())
            .is_some_and(|(b, _)| {
                b.asked.revision == input.revision && Some(b.asked.line) == input.caret_line
            })
    }

    /// The syntax folds of the current revision, once answered.
    pub fn syntax_folds(&self, id: DocumentId) -> Option<&ide_languages::SyntaxFolds> {
        let d = self.documents.get(&id)?;
        d.syntax
            .as_ref()?
            .folds
            .as_ref()
            .filter(|f| f.revision == d.revision().0)
            .map(|f| &f.folds)
    }

    pub fn syntax_parse_time(&self, id: DocumentId) -> Option<Duration> {
        self.documents.get(&id)?.syntax.as_ref()?.parse_time
    }

    /// Decorations for `lines`, ordered by layer.
    pub fn decorations(&self, id: DocumentId, lines: Range<usize>) -> Vec<Decoration> {
        let Some(doc) = self.documents.get(&id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        self.decorations
            .patterns(&doc.text, &doc.language, lines.clone(), &mut out);
        let input = self.scan_input(doc);
        self.decorations.computed(
            id.0,
            &input,
            &|extension, key| self.decoration_setting(extension, key, doc.language.as_str()),
            lines.clone(),
            &mut out,
        );
        diagnostic_decorations(&doc.text, &doc.diagnostics, &doc.inactive, lines, &mut out);
        out.sort_by_key(|d| d.layer);
        out
    }

    /// Notes, tints and marks that extensions put on whole lines of
    /// `lines`, by line. Empty, and no work, while no such extension is on.
    pub fn line_decorations(
        &self,
        id: DocumentId,
        lines: Range<usize>,
    ) -> Vec<ide_contracts::decorations::LineDecoration> {
        let mut all = self.provided_line_decorations(id, lines.clone());
        all.extend(self.schedule_notes(id, &lines));
        all
    }

    fn provided_line_decorations(
        &self,
        id: DocumentId,
        lines: Range<usize>,
    ) -> Vec<ide_contracts::decorations::LineDecoration> {
        let Some(doc) = self.documents.get(&id) else {
            return Vec::new();
        };
        if !self.decorations.has_lines() {
            return Vec::new();
        }
        let caret_line = doc
            .text
            .char_to_line(doc.selection.head.min(doc.text.len_chars()));
        let caret_change = (self.decorations.reads_changes() && lines.contains(&caret_line))
            .then(|| self.last_change(id, caret_line))
            .flatten();
        let problems = crate::decorations::problems_on(&doc.text, &doc.diagnostics, &lines);
        let known = if self.decorations.reads_requirements() {
            self.requirements_on(id, lines.clone())
        } else {
            Vec::new()
        };
        let requirements: Vec<_> = known.iter().map(|k| k.fact()).collect();
        let coverage = self.coverage_on(id, &lines);
        if problems.is_empty()
            && caret_change.is_none()
            && requirements.is_empty()
            && coverage.is_empty()
        {
            return Vec::new();
        }
        let language = doc.language.as_str();
        let input = self.scan_input(doc);
        let facts = ide_contracts::decorations::Facts {
            problems: &problems,
            caret_line: input.caret_line,
            caret_change,
            requirements: &requirements,
            coverage,
            now: package_ops::unix_now(),
        };
        self.decorations.of_lines(
            language,
            input.tab_size,
            &facts,
            &|extension, key| self.decoration_setting(extension, key, language),
            &lines,
        )
    }

    /// What a computed decoration scan of `doc` reads.
    fn scan_input<'a>(&'a self, doc: &'a OpenDocument) -> crate::decorations::ScanInput<'a> {
        crate::decorations::ScanInput {
            document: &doc.text,
            revision: doc.revision().0,
            language: doc.language.as_str(),
            tab_size: self.settings.formatting_for(doc.language.as_str()).tab_size,
            comments: self.languages.get(&doc.language).map_or_else(
                Default::default,
                ide_languages::LanguageDefinition::comment_marks,
            ),
            caret_line: Some(
                doc.text
                    .char_to_line(doc.selection.head.min(doc.text.len_chars())),
            ),
            // The last answer stands until the next, so that the guide does
            // not jump while typing, but not once lines came or went.
            block: doc
                .syntax
                .as_ref()
                .and_then(|s| s.block.as_ref())
                .filter(|(_, lines)| *lines == doc.text.len_lines())
                .and_then(|(answer, _)| answer.block.as_ref()),
        }
    }

    /// A computed provider's decorations of its fixed settings sample,
    /// with the extension's current settings: `(language, text,
    /// decorations)`. Works while the extension is disabled and never
    /// activates it; `None` for an extension without a previewable
    /// provider.
    pub fn decoration_preview(
        &self,
        extension: &str,
    ) -> Option<(
        &'static str,
        &'static str,
        Vec<ide_contracts::decorations::ComputedDecoration>,
    )> {
        let id = extension.to_owned();
        let provider = self.decorations.preview_provider(&id)?;
        let (language, text) = provider.preview()?;
        let lookup = |key: &str| self.decoration_setting(&id, key, language);
        let tab_size = self.settings.formatting_for(language).tab_size;
        let found =
            crate::decorations::preview(provider.as_ref(), language, text, tab_size, &lookup);
        Some((language, text, found))
    }

    /// An extension setting as a decoration provider reads it, for the
    /// open workspace and `language`.
    fn decoration_setting(
        &self,
        extension: &str,
        key: &str,
        language: &str,
    ) -> Option<ide_contracts::decorations::SettingValue> {
        use ide_contracts::decorations::SettingValue;
        use ide_extensions::SettingData;
        Some(
            match self
                .extension_setting(extension, key, Some(language))?
                .value
            {
                SettingData::Bool(b) => SettingValue::Bool(b),
                SettingData::Integer(n) => SettingValue::Integer(n),
                SettingData::Text(t) => SettingValue::Text(t),
                SettingData::List(l) => SettingValue::List(l),
            },
        )
    }

    /// Fill checkpoints that visible-line requests are waiting for, in
    /// bounded steps, and mark the documents that can now be drawn.
    fn decorations_tick(&mut self) {
        let waiting = self.decorations.pending_documents();
        if waiting.is_empty() {
            return;
        }
        let inputs: BTreeMap<u64, crate::decorations::ScanInput> = waiting
            .iter()
            .filter_map(|d| {
                let doc = self.documents.get(&DocumentId(*d))?;
                Some((*d, self.scan_input(doc)))
            })
            .collect();
        let (ready, more) = self.decorations.fill(&inputs, &|doc, extension, key| {
            let language = inputs.get(&doc).map_or("", |i| i.language);
            self.decoration_setting(extension, key, language)
        });
        for doc in ready {
            self.mark(crate::invalidations::Invalidation::Decorations {
                doc: Some(crate::invalidations::document(DocumentId(doc))),
            });
        }
        if more {
            (self.waker)();
        }
    }

    /// The lexical highlighters of the languages whose analysis provider
    /// has one and that have no grammar: for their files as decorations,
    /// for their snippets in other languages on the syntax worker, both
    /// with the extension's settings. Follows enablement, like the
    /// analysis itself (ADR 0095); the choice between analyser and server
    /// does not change colours.
    pub(crate) fn bind_highlighters(&mut self) {
        let mut highlighters: Vec<std::sync::Arc<dyn ide_contracts::decorations::ScanProvider>> =
            Vec::new();
        let mut lexical = Vec::new();
        for language in self.languages.iter() {
            let id = language.id.as_str();
            let highlighter = language
                .providers
                .get(ProviderRole::Analysis)
                .filter(|_| language.grammar.is_none())
                .and_then(|p| self.providers.get(p))
                .filter(|p| p.origin() == ide_contracts::Origin::BuiltIn)
                .and_then(|p| p.highlighter())
                .filter(|h| h.applies_to(id));
            let Some(highlighter) = highlighter else {
                continue;
            };
            let extension = highlighter.id().split_once('/').map_or("", |(e, _)| e);
            let settings = highlighter
                .state_settings()
                .iter()
                .filter_map(|key| {
                    let value = self.decoration_setting(extension, key, id)?;
                    Some(((*key).to_owned(), value))
                })
                .collect();
            lexical.push(ide_languages::LexicalLanguage {
                language: language.id.clone(),
                highlighter: std::sync::Arc::clone(&highlighter),
                settings,
            });
            if !highlighters.iter().any(|h| h.id() == highlighter.id()) {
                highlighters.push(highlighter);
            }
        }
        self.syntax.set_lexical(lexical);
        if self.decorations.set_highlighters(highlighters) {
            self.mark(crate::invalidations::Invalidation::Decorations { doc: None });
        }
    }

    /// Bound computed decoration providers (`sorite.decorations` 2), in
    /// binding order: only those of active extensions.
    pub fn decoration_providers(&self) -> Vec<String> {
        self.decorations.bound_ids()
    }

    /// Cached decoration checkpoints, as (document, provider, checkpoints),
    /// for resource reports.
    pub fn decoration_caches(&self) -> Vec<(DocumentId, String, usize)> {
        self.decorations
            .cached()
            .into_iter()
            .map(|(d, p, n)| (DocumentId(d), p, n))
            .collect()
    }

    /// The colour of a role (`editor.bracketNesting.2`): the user's
    /// appearance override, else the active theme's, else the role
    /// sequence's fallback for a light or dark theme. `None` for a role
    /// the host does not know.
    pub fn colour_role(&self, role: &str) -> Option<crate::theme::Rgba> {
        let (sequence, n) = ide_contracts::colour_roles::role(role)?;
        if let Some(colour) = self
            .settings
            .appearance
            .overrides
            .colours
            .get(role)
            .and_then(|c| crate::theme::Rgba::parse(c))
        {
            return Some(colour);
        }
        if let Some(colour) = self.theme.editor.roles.get(role) {
            return Some(*colour);
        }
        let dark = self.theme.variant() == crate::theme::ThemeVariant::Dark;
        crate::theme::Rgba::parse(sequence.fallback(dark)[n - 1])
    }

    pub fn capabilities(&self, id: DocumentId) -> DocumentCapabilities {
        let mut caps = DocumentCapabilities::default();
        let Some(doc) = self.documents.get(&id) else {
            return caps;
        };
        if doc.syntax.as_ref().is_some_and(|s| s.failed.is_none()) {
            caps.syntax.insert(Capability::SyntaxHighlighting);
        }
        if let SemanticStatus::Service {
            state: ServiceState::Running,
            capabilities,
            ..
        } = self.language_status(id).semantic
        {
            caps.semantic = capabilities;
        }
        caps
    }

    /// The language version a file is compiled as, when its project's files
    /// say so (P4-035). Nothing is run to find it.
    pub fn language_version(&self, id: DocumentId) -> Option<ide_languages::LanguageVersion> {
        let path = &self.documents.get(&id)?.path;
        let project = self.project_context_for(path)?;
        self.providers
            .get(&project.provider)?
            .language_version(project, path)
    }

    pub fn language_status(&self, id: DocumentId) -> LanguageStatus {
        let Some(doc) = self.documents.get(&id) else {
            return LanguageStatus {
                language: String::new(),
                grammar: None,
                syntax_too_large: false,
                semantic: SemanticStatus::NoServer,
                generated: None,
                third_party: None,
            };
        };
        let definition = self.languages.get(&doc.language);
        let language = definition.map_or_else(|| doc.language.to_string(), |d| d.name.clone());
        let grammar = doc
            .syntax
            .as_ref()
            .filter(|s| s.has_tree)
            .map(|s| s.grammar);
        let syntax_too_large = definition.is_some_and(|d| d.grammar.is_some())
            && doc.text.len_bytes() > ide_languages::syntax::MAX_SYNTAX_BYTES;
        let semantic = match definition.and_then(|d| d.server.as_ref()) {
            None => SemanticStatus::NoServer,
            Some(server) if !self.profile.languages.allows(&server.id) => {
                SemanticStatus::DisabledByProfile {
                    server: server.id.clone(),
                }
            }
            Some(server) if doc.service.is_none() && doc.is_large() => {
                SemanticStatus::LargeDocument {
                    server: server.id.clone(),
                }
            }
            Some(server) => match self.owner_root(&doc.path) {
                None => SemanticStatus::OutsideWorkspace,
                Some(ws) if !ws.trust().is_trusted() => SemanticStatus::RestrictedWorkspace {
                    server: server.id.clone(),
                },
                Some(ws) => {
                    let key = doc.service.clone().unwrap_or_else(|| ServiceKey {
                        root: self
                            .service_root(&doc.path, &doc.language)
                            .unwrap_or_else(|| ws.root().to_path_buf()),
                        server_id: server.id.clone(),
                        target: self.target_of(&doc.path),
                    });
                    match self.services.status(&key) {
                        Some(status) => SemanticStatus::Service {
                            server: server.id.clone(),
                            state: status.state,
                            capabilities: status.capabilities,
                            slow_start: self.services.is_starting_slowly(&key),
                        },
                        None => SemanticStatus::Service {
                            server: server.id.clone(),
                            state: ServiceState::Stopped,
                            capabilities: CapabilitySet::empty(),
                            slow_start: false,
                        },
                    }
                }
            },
        };
        LanguageStatus {
            language,
            grammar,
            syntax_too_large,
            semantic,
            generated: ide_languages::formats::classify(&doc.path).and_then(|c| c.lockfile),
            third_party: definition
                .and_then(|d| d.server.as_ref())
                .and_then(|server| self.third_party_label(&server.id)),
        }
    }

    /// Restart every language service used by open documents.
    pub fn restart_language_services(&mut self) {
        self.reset_semantics();
        for doc in self.documents.values_mut() {
            doc.unloaded = None;
            doc.reclaimed = false;
        }
        let keys: BTreeSet<_> = self
            .documents
            .values()
            .filter_map(|d| d.service.clone())
            .collect();
        self.reported_failures.clear();
        for key in keys {
            if let Err(err) = self.services.restart(&key) {
                self.notices.push(Notice::Error(err.to_string()));
            }
        }
        self.attach_unattached();
    }

    /// Whether some language is served by `server_id` now.
    fn languages_use(&self, server_id: &str) -> bool {
        self.languages
            .iter()
            .any(|l| l.server.as_ref().is_some_and(|s| s.id == server_id))
    }

    fn attach_unattached(&mut self) {
        let unattached: Vec<_> = self
            .documents
            .values()
            .filter(|d| d.service.is_none())
            .map(|d| d.id)
            .collect();
        for id in unattached {
            self.attach_service(id);
        }
    }

    /// The folder a language server for `path` is rooted at: the deepest
    /// discovered project of `language` (or of a language with the same
    /// project provider, such as a C file in a C++ project) that contains
    /// the file, else the workspace root. One server runs per root, never
    /// per file. `None` while discovery for a language with a project
    /// provider has not finished.
    pub(crate) fn service_root(&self, path: &Path, language: &LanguageId) -> Option<PathBuf> {
        // The root that owns the file; a server never spans roots.
        let workspace = self.owner_root(path)?;
        let project_provider = self
            .languages
            .get(language)
            .and_then(|l| l.providers.get(ProviderRole::Project));
        let has_projects = project_provider.is_some();
        match &self.projects {
            ProjectsState::Ready(_) => {
                // The shared model (P4-007): the active context among the
                // projects the file belongs to, else the deepest project
                // root holding it.
                let model = self.project_model.model();
                let fits = |p: &ide_languages::provider::ProjectDescriptor| {
                    (&p.language == language || Some(&p.provider) == project_provider)
                        && p.root.starts_with(workspace.root())
                };
                let members: Vec<&ide_languages::provider::ProjectDescriptor> = model
                    .membership(path)
                    .into_iter()
                    .map(|m| &model.projects[m.project].descriptor)
                    .filter(|p| fits(p))
                    .collect();
                let chosen = self
                    .project_context_for(path)
                    .filter(|c| members.iter().any(|m| m.id == c.id));
                let root = chosen
                    .or(members.first().copied())
                    .map(|p| p.root.clone())
                    .or_else(|| {
                        model
                            .projects
                            .iter()
                            .map(|p| &p.descriptor)
                            .filter(|p| fits(p) && path.starts_with(&p.root))
                            .map(|p| p.root.clone())
                            .max_by_key(|root| root.components().count())
                    });
                Some(root.unwrap_or_else(|| workspace.root().to_path_buf()))
            }
            ProjectsState::Failed(_) => Some(workspace.root().to_path_buf()),
            _ if !has_projects => Some(workspace.root().to_path_buf()),
            _ => None,
        }
    }

    /// Register a document with its language service if policy allows.
    pub(crate) fn attach_service(&mut self, id: DocumentId) {
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        if doc.service.is_some() || doc.unloaded.is_some() || doc.reclaimed || doc.is_large() {
            return;
        }
        // Authorised by the root that owns the document.
        if self
            .authorize_in(Permission::WorkspaceExecution, &doc.path)
            .is_err()
        {
            return;
        }
        // The document's own folder must not be restricted either.
        if let Some(parent) = doc.path.parent()
            && self
                .scope_check_for(Permission::WorkspaceExecution, &doc.path)
                .is_none_or(|c| c.allows_path(parent).is_err())
        {
            return;
        }
        let Some(server) = self
            .languages
            .get(&doc.language)
            .and_then(|d| d.server.clone())
        else {
            return;
        };
        if !self.profile.languages.allows(&server.id) {
            return;
        }
        let Some(uri) = doc.uri.clone() else { return };
        let (path, language) = (doc.path.clone(), doc.language.clone());
        let root = match self.service_root(&path, &language) {
            Some(root) => root,
            None => {
                // Project discovery decides the root; attached when it ends.
                let _ = self.request_projects();
                if matches!(self.projects, ProjectsState::Discovering) {
                    return;
                }
                match self.owner_root(&path) {
                    Some(workspace) => workspace.root().to_path_buf(),
                    None => return,
                }
            }
        };
        let key = ServiceKey {
            target: self.target_of(&root),
            root: root.clone(),
            server_id: server.id.clone(),
        };
        // An alternative server for this project is still ending: attached
        // when it has.
        if self.rival_is_alive(&key) {
            return;
        }
        let server = match self.launch_config(&server, &language, &root) {
            Ok(server) => server,
            Err(reason) => {
                if self.reported_failures.insert(key) {
                    self.notices.push(Notice::Warning(format!(
                        "{reason}. Syntax highlighting still works; semantic features are unavailable."
                    )));
                }
                return;
            }
        };
        // The server runs at its root and can reach everything below it.
        if let Err(reason) = self.authorize_scope(Permission::WorkspaceExecution, &key.root) {
            if self.reported_failures.insert(key) {
                self.notices.push(Notice::Warning(format!(
                    "{reason}. Language features are off there; syntax highlighting still works."
                )));
            }
            return;
        }
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        let version = doc.lsp_version();
        let language_id = doc.language.to_string();
        let text = &doc.text;
        match self
            .services
            .open_document(&key, &server, uri, &language_id, version, || text.text())
        {
            Ok(()) => {
                self.documents.get_mut(&id).expect("exists").service = Some(key);
                // A served document hides its stored (closed-file) problems.
                if self.semantic.diagnostics.has_files() {
                    self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
                }
            }
            Err(ide_languages::lsp::ServiceError::Client(
                ide_languages::lsp::ClientError::Disconnected,
            )) => {
                // The server process ended (it may never have started): the
                // service's own Crashed or Failed state reports that once,
                // with the reason, so the closed connection adds nothing.
                log::debug!("didOpen on an ended language server: {}", key.server_id);
            }
            Err(err) => {
                if self.reported_failures.insert(key) {
                    self.notices.push(Notice::Warning(format!(
                        "{err}. Syntax highlighting still works; semantic features are unavailable."
                    )));
                }
            }
        }
    }

    /// Process language-service events and timers.
    pub fn poll(&mut self, now: Instant) -> Vec<IdeEvent> {
        let events = self.poll_events(now);
        for event in &events {
            // Shown to the person: no longer only a lease's (P4-034B).
            if let IdeEvent::Navigate(id) = event {
                self.analysis_adopt(*id);
            }
        }
        self.log_notice_events(&events);
        events
    }

    fn poll_events(&mut self, now: Instant) -> Vec<IdeEvent> {
        let mut events: Vec<IdeEvent> = std::mem::take(&mut self.notices)
            .into_iter()
            .map(IdeEvent::Notice)
            .collect();
        events.append(&mut self.pending_events);
        let done = self.background.take();
        let done = self.through_targets(done, &mut events);
        self.apply_job_results(done, &mut events);
        self.recovery_tick(now);
        self.semantics_tick(now, &mut events);
        self.subsystems_poll(now);
        self.project_model_tick();
        self.agent_sessions_tick();
        self.analysis_leases_tick(now);
        self.credentials_tick();
        self.hosting_tick();
        self.services_tick();
        self.resources_tick();
        self.reclaim_tick(now);
        self.decorations_tick();
        self.bookmarks_tick(now);
        self.scratchpads_tick(now);
        self.tests_tick(now);
        self.coverage_tick();
        self.build_reports_tick();
        self.generated_code_tick();
        self.code_health_tick();
        self.documentation_checks_tick();
        self.migrations_tick();
        self.profiling_tick();
        self.index_store_tick();
        self.indexing_tick();
        self.symbols_tick(&mut events);
        self.ai_tick(now);
        self.start_queued_tasks_if_any();
        self.workspace_analysis_tick();
        self.unused_declaration_tick();
        self.change_impact_tick();
        self.architecture_tick();
        self.graphs_tick();
        self.guidance_tick();
        self.mcp_tick();
        self.history_context_tick();
        self.structural_tick();
        self.markers_tick();
        self.framework_tick();
        self.injection_tick(&mut events);
        self.components_tick(&mut events);
        self.api_vcs_tick();
        self.json_schema_vcs_tick();
        self.query_tick();
        self.debug_tick(now, &mut events);
        self.extensions_teardown_tick(now);
        self.extension_packages_tick();
        #[cfg(feature = "extension-modules")]
        self.extension_modules_tick(now);
        self.icon_packs_tick();
        self.pictures_tick();
        self.extension_suggestions_tick();
        self.agent_cleanup_tick(now);
        self.flush_structured();
        self.analysis_tick(now);
        self.accessibility_tick();
        self.gherkin_tick();
        self.localization_tick();
        self.schema_download_tick(&mut events);
        if self.apply_syntax_updates()
            | self.apply_structured_results()
            | self.refresh_schedules()
            | self.search_progressed()
        {
            events.push(IdeEvent::Changed);
        }
        self.watch_tick(now, &mut events);
        self.vcs_tick(now, &mut events);
        self.toolchains_tick(&mut events);
        self.managed_tick();
        self.requirements_tick(&mut events);
        // Run sessions move on from task and debug results.
        if self.run_sessions_active() {
            self.sync_run_sessions();
        }
        // After tasks, version control and installs took their results.
        if self.notifications_running() {
            self.sync_operation_notifications();
        }
        for event in self.services.poll(now) {
            match event {
                ManagerEvent::Ready { key } => {
                    for uri in self.services.documents_awaiting_open(&key) {
                        if let Some(doc) = self
                            .documents
                            .values()
                            .find(|d| d.uri.as_ref() == Some(&uri))
                        {
                            let (version, text) = (doc.lsp_version(), doc.text.text());
                            if let Err(err) = self.services.send_open(&key, &uri, version, text) {
                                log::warn!("didOpen failed: {err}");
                            }
                        }
                    }
                    events.push(IdeEvent::Changed);
                }
                ManagerEvent::StateChanged { key, state } => {
                    let notice = match &state {
                        ServiceState::Crashed { message } => Some(Notice::Warning(format!(
                            "{} crashed and will restart: {message}",
                            key.server_id
                        ))),
                        ServiceState::Failed { message } => {
                            // Reported here; documents opened later on this
                            // service add no second notice.
                            self.reported_failures.insert(key.clone());
                            Some(Notice::Error(format!(
                                "{} stopped: {message}. Use \"Restart Language Servers\" to try again.",
                                key.server_id
                            )))
                        }
                        _ => None,
                    };
                    if let ServiceState::Crashed { message } | ServiceState::Failed { message } =
                        &state
                    {
                        self.note_server_error(&key.server_id, message);
                    }
                    if let Some(notice) = notice {
                        // A service in trouble: its notification opens the
                        // Resources view, where it can be restarted (030).
                        self.notifications.target_notice(
                            notice.text(),
                            crate::notifications::NotificationTarget::View("resources".into()),
                        );
                        events.push(IdeEvent::Notice(notice));
                    }
                    if !matches!(state, ServiceState::Running | ServiceState::Starting) {
                        self.clear_stored_diagnostics(&key.server_id);
                        for doc in self
                            .documents
                            .values_mut()
                            .filter(|d| d.service.as_ref() == Some(&key))
                        {
                            doc.diagnostics.clear();
                            doc.inactive.clear();
                            doc.diagnostics_freshness = DiagnosticsFreshness::None;
                        }
                        self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
                    }
                    if state == ServiceState::Stopped && !self.languages_use(&key.server_id) {
                        // Replaced by another server, which waited for it.
                        self.attach_unattached();
                    }
                    events.push(IdeEvent::Changed);
                }
                ManagerEvent::Diagnostics {
                    key,
                    uri,
                    version,
                    diagnostics,
                } => {
                    let diagnostics = crate::semantics::without_repeats(diagnostics);
                    let open = self
                        .documents
                        .values()
                        .any(|d| d.uri.as_ref() == Some(&uri));
                    let applied = self.apply_diagnostics(&key, &uri, version, diagnostics.clone());
                    // The problems list keeps what every file last got;
                    // stale versions for open documents are not kept.
                    if applied || !open {
                        self.store_diagnostics(&key, &uri, version, &diagnostics);
                        events.push(IdeEvent::Changed);
                    }
                }
                ManagerEvent::InactiveRegions {
                    key,
                    uri,
                    version,
                    regions,
                } => {
                    if self.apply_inactive_regions(&key, &uri, version, &regions) {
                        events.push(IdeEvent::Changed);
                    }
                }
                ManagerEvent::Semantic {
                    tag,
                    op,
                    generation,
                    result,
                } => {
                    self.finish_semantic(tag, op, generation, result, &mut events);
                }
                ManagerEvent::Log {
                    key,
                    level,
                    message,
                } => self.log_language(&key.server_id, level, &message),
                ManagerEvent::Command { tag, result, .. } => {
                    if !self.refactor_command_answered(tag, &result, &mut events) {
                        self.debug_command_answered(tag, result);
                    }
                }
                ManagerEvent::ApplyEdit {
                    key,
                    generation,
                    label,
                    edit,
                } => {
                    self.refactor_edit_arrived(&key, generation, label, edit, &mut events);
                }
                ManagerEvent::Message { key, message } => {
                    events.push(IdeEvent::Notice(Notice::Info(format!(
                        "{}: {message}",
                        key.server_id
                    ))));
                }
                // Shown with the server's status; plans check it when
                // asked and answered (`semantic_readiness`).
                ManagerEvent::Readiness { .. } => events.push(IdeEvent::Changed),
                ManagerEvent::StartingSlowly { key } => {
                    self.log_language(
                        &key.server_id,
                        ide_languages::lsp::LogLevel::Info,
                        "takes longer than usual to start and is at work: Sorite waits for it",
                    );
                    events.push(IdeEvent::Changed);
                }
                ManagerEvent::Refresh { key, kind } => {
                    self.semantic_refresh(&key, kind);
                    events.push(IdeEvent::Changed);
                }
            }
        }
        events
    }

    /// Take the syntax worker's latest results. Results for an older
    /// revision are still stored (they are mapped through later edits when
    /// drawn); a newer one is impossible because revisions only grow.
    fn apply_syntax_updates(&mut self) -> bool {
        let mut changed = false;
        let mut embedded = Vec::new();
        for (key, answer) in self.syntax.take_enclosing() {
            self.selection_syntax_answer(DocumentId(key), answer);
            changed = true;
        }
        for (key, answer) in self.syntax.take_blocks() {
            let id = DocumentId(key);
            if let Some(doc) = self.documents.get_mut(&id)
                && doc.revision().0 == answer.asked.revision
                && let Some(syntax) = doc.syntax.as_mut()
            {
                let moved = syntax.block.as_ref().map(|(b, _)| &b.block) != Some(&answer.block);
                syntax.block = Some((answer, doc.text.len_lines()));
                if moved {
                    self.mark(crate::invalidations::Invalidation::Decorations {
                        doc: Some(crate::invalidations::document(id)),
                    });
                    changed = true;
                }
            }
        }
        for (key, answer) in self.syntax.take_folds() {
            if let Some(syntax) = self
                .documents
                .get_mut(&DocumentId(key))
                .and_then(|d| d.syntax.as_mut())
            {
                syntax.folds = Some(answer);
                changed = true;
            }
        }
        for (key, update) in self.syntax.take_updates() {
            let Some(doc) = self.documents.get_mut(&DocumentId(key)) else {
                continue; // closed since
            };
            let Some(syntax) = &mut doc.syntax else {
                continue;
            };
            match update {
                SyntaxUpdate::Highlights {
                    highlights,
                    has_tree,
                    parse_time,
                    regions,
                } => {
                    if let Some(set) = regions {
                        embedded.push((DocumentId(key), set));
                    }
                    if syntax
                        .highlights
                        .as_ref()
                        .is_some_and(|h| h.revision > highlights.revision)
                    {
                        continue;
                    }
                    syntax.since.retain(|(r, _)| *r > highlights.revision);
                    if syntax.since.is_empty() {
                        syntax.since_overflow = false;
                    }
                    syntax.highlights = Some(highlights);
                    syntax.has_tree = has_tree;
                    syntax.parse_time = parse_time;
                }
                SyntaxUpdate::Failed(message) => {
                    self.notices.push(Notice::Warning(message.clone()));
                    syntax.failed = Some(message);
                    syntax.highlights = None;
                }
            }
            changed = true;
        }
        for (id, set) in embedded {
            self.embedded_regions_arrived(id, set);
        }
        changed
    }

    fn apply_job_results(&mut self, done: Vec<(JobId, Outcome)>, events: &mut Vec<IdeEvent>) {
        for (job, outcome) in done {
            let Some(pending) = self.jobs.remove(&job) else {
                continue; // cancelled
            };
            match (pending, outcome) {
                (PendingJob::Scratches, outcome) => {
                    self.finish_scratches(job, outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::IgnoreRules, outcome) => {
                    self.finish_ignore_effect(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Paste, outcome) => {
                    self.finish_paste(job, outcome);
                    events.push(IdeEvent::Changed);
                }
                // Also when it was skipped: the next question waits for it.
                (PendingJob::Regex, outcome) => {
                    self.finish_regex(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Bytes, outcome) => {
                    self.finish_bytes(job, outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Migrations, outcome) => {
                    self.finish_migration_reading(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Localization, outcome) => {
                    self.finish_localization(job, outcome, events);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Gherkin, outcome) => {
                    self.finish_gherkin(job, outcome, events);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Accessibility, outcome) => {
                    self.finish_accessibility(job, outcome, events);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::StyleSheets, outcome) => {
                    self.finish_style_sheets(outcome, events);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Documentation, outcome) => {
                    self.finish_documentation_check(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::CodeHealth, outcome) => {
                    self.finish_code_health(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Crash, outcome) => {
                    self.finish_crash(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Layout, outcome) => {
                    self.finish_layout(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Binary, outcome) => {
                    self.finish_binary(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::BuildReport, outcome) => {
                    self.finish_build_report(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::GeneratedCode, outcome) => {
                    self.finish_generated_code(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Snapshots, outcome) => {
                    self.finish_snapshots(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Recovery { key, write }, Outcome::Skipped) => {
                    self.finish_recovery_job(key, write, Err("cancelled".into()));
                }
                (PendingJob::AgentScan { call, epoch }, outcome) => {
                    // Only the call's own job; a cancelled call is gone.
                    if self
                        .agent_scans
                        .running
                        .get(&call)
                        .is_none_or(|(id, _)| *id != job)
                    {
                        continue;
                    }
                    self.agent_scans.running.remove(&call);
                    let result = match outcome {
                        _ if epoch != self.permission_epoch => Err(ide_ai::tools::ToolError::new(
                            ide_ai::tools::ToolErrorKind::Stale,
                            "the workspace or its permissions changed during the scan",
                        )),
                        Outcome::AgentScanned(result) => result,
                        _ => Err(ide_ai::tools::ToolError::new(
                            ide_ai::tools::ToolErrorKind::Stale,
                            "cancelled",
                        )),
                    };
                    self.agent_scans.done.insert(call, result);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Roots { .. }, Outcome::Skipped) => {
                    self.root_requests.finish(job);
                }
                (_, Outcome::Skipped) => {}
                (
                    PendingJob::Roots {
                        kind,
                        generation,
                        epoch,
                    },
                    Outcome::RootsResolved(resolved),
                ) => {
                    self.finish_roots(job, kind, generation, epoch, resolved, events);
                }
                (PendingJob::Discover { epoch, providers }, Outcome::Discovered(result)) => {
                    if epoch != self.roots_generation || providers != self.providers_generation {
                        continue;
                    }
                    self.discovery = None;
                    let before = self.stale_projects.take();
                    self.mark(crate::invalidations::Invalidation::Tasks);
                    self.projects = match result {
                        Ok(report) => {
                            for (provider, message) in &report.failures {
                                events.push(IdeEvent::Notice(Notice::Warning(format!(
                                    "project discovery by {provider} failed: {message}"
                                ))));
                            }
                            ProjectsState::Ready(report)
                        }
                        Err(ProviderError::Cancelled) => ProjectsState::NotRequested,
                        Err(err) => ProjectsState::Failed(err.to_string()),
                    };
                    if let ProjectsState::Ready(report) = &self.projects {
                        let languages: BTreeSet<String> = report
                            .projects
                            .iter()
                            .map(|p| p.language.as_str().to_owned())
                            .collect();
                        let languages: Vec<&str> = languages.iter().map(String::as_str).collect();
                        self.toolchains_activate_languages(&languages);
                        self.requirements_projects_found();
                    }
                    let kinds: BTreeSet<String> = match &self.projects {
                        ProjectsState::Ready(report) => report
                            .projects
                            .iter()
                            .map(|p| p.language.as_str().to_owned())
                            .collect(),
                        _ => BTreeSet::new(),
                    };
                    self.apply_toolchain_selections();
                    self.migrate_toolchain_selections();
                    // Most changes of a project file change nothing the
                    // report says: the model from before holds.
                    match (&self.projects, &before) {
                        (ProjectsState::Ready(now), Some(before)) if now == before => {
                            self.project_model_is(crate::project_model::Freshness::Ready);
                        }
                        _ => self.project_model_rebuild(),
                    }
                    self.sync_provider_tasks();
                    self.attach_unattached();
                    self.extensions_projects_found(&kinds);
                    self.request_extension_suggestions();
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Open { epoch, reveal, .. }, Outcome::Opened(result)) => {
                    if epoch != self.workspace_epoch {
                        continue;
                    }
                    match result {
                        Ok((canonical, text, fingerprint)) => {
                            // Opened meanwhile (two requests for one file).
                            let id = match self.documents.values().find(|d| d.path == canonical) {
                                Some(doc) => doc.id,
                                None => self.insert_document(canonical, text, Some(fingerprint)),
                            };
                            if let Some(position) = reveal {
                                self.reveal(id, position, events);
                            }
                            events.push(IdeEvent::Navigate(id));
                        }
                        Err(err) => events.push(IdeEvent::Notice(Notice::Error(err.to_string()))),
                    }
                }
                (PendingJob::Analyse { epoch, path }, Outcome::Opened(result)) => {
                    if epoch == self.workspace_epoch {
                        self.analysis_loaded(&path, result);
                        events.push(IdeEvent::Changed);
                    }
                }
                (
                    PendingJob::Reload {
                        doc,
                        revision,
                        automatic,
                    },
                    Outcome::Reloaded(result),
                ) => {
                    let Some(current) = self.documents.get(&doc) else {
                        continue;
                    };
                    let name = current.file_name();
                    if current.revision() != revision {
                        // Edited while reading: never discard those edits.
                        if automatic {
                            if let Some(d) = self.documents.get_mut(&doc) {
                                d.disk_state = DiskState::ModifiedOnDisk;
                            }
                            events.push(IdeEvent::Notice(Notice::Warning(format!(
                                "{name} changed on disk and has unsaved changes here; choose Reload, Compare or Keep mine"
                            ))));
                        } else {
                            events.push(IdeEvent::Notice(Notice::Info(format!(
                                "Reload of {name} was cancelled because it was edited meanwhile"
                            ))));
                        }
                        continue;
                    }
                    let quiet = self.is_analysis_only(doc);
                    match result {
                        Err(err) if quiet => {
                            self.analysis_file_lost(doc, &analysis_leases::open_failure(&err))
                        }
                        Ok((fresh, fingerprint)) => {
                            self.apply_reload(doc, fresh, fingerprint);
                            if automatic && !quiet {
                                events.push(IdeEvent::Notice(Notice::Info(format!(
                                    "{name} changed on disk and was reloaded"
                                ))));
                            }
                            events.push(IdeEvent::Changed);
                        }
                        Err(err) => events.push(IdeEvent::Notice(Notice::Error(err.to_string()))),
                    }
                }
                (PendingJob::Save { doc, marker, path }, Outcome::Saved(result)) => {
                    self.finish_save(doc, marker, path, result, events);
                }
                (PendingJob::Probe { doc, known }, Outcome::Probed(probe)) => {
                    // A save or reload since the check changed what is known.
                    if self
                        .documents
                        .get(&doc)
                        .is_some_and(|d| d.fingerprint == Some(known))
                        && !self.is_saving(doc)
                    {
                        self.apply_probe(doc, probe, true, events);
                    }
                }
                (PendingJob::List { root, job }, Outcome::Listed(listing)) => {
                    if let Some(workspace) = self.root_mut(root)
                        && workspace.tree.finish_expand(&job, listing)
                    {
                        events.push(IdeEvent::Changed);
                    }
                }
                (PendingJob::FileOp { epoch, op }, Outcome::FileOpDone(result)) => {
                    self.finish_file_op(epoch, op, result, events);
                }
                (
                    PendingJob::Search {
                        epoch,
                        generation,
                        refresh,
                    },
                    Outcome::Searched(output),
                ) => {
                    if refresh {
                        self.finish_search_refresh(epoch, generation, output, events);
                    } else {
                        self.finish_search(epoch, generation, output, events);
                    }
                }
                (PendingJob::Recovery { key, write }, Outcome::FileOpDone(result)) => {
                    self.finish_recovery_job(key, write, result);
                }
                (PendingJob::History { read }, Outcome::History(outcome)) => {
                    self.finish_history(read, outcome, events);
                }
                (PendingJob::Resources { id, mode, epoch }, Outcome::Resources(outcome)) => {
                    self.finish_resources(id, mode, epoch, outcome, events);
                }
                (PendingJob::ExtensionPackage, outcome) => {
                    self.finish_extension_package(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Table, outcome) => {
                    self.finish_table(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Graph, outcome) => {
                    self.finish_graph(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::JsonSchema, outcome) => {
                    self.finish_json_schema(outcome, events);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Api, outcome) => {
                    self.finish_api(outcome, events);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Data, outcome) => {
                    self.finish_data_tool(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::Picture, outcome) => {
                    self.finish_picture(outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::IconPack(id), outcome) => {
                    self.finish_icon_pack(&id, outcome);
                    events.push(IdeEvent::Changed);
                }
                (PendingJob::SaveSet(pending), Outcome::SaveSet(outcome)) => {
                    self.finish_save_set(pending, outcome, events);
                }

                (pending, _) => log::error!("mismatched background result for {pending:?}"),
            }
        }
    }

    fn finish_save(
        &mut self,
        id: DocumentId,
        marker: SaveMarker,
        path: PathBuf,
        result: Result<Fingerprint, crate::fsio::WriteError>,
        events: &mut Vec<IdeEvent>,
    ) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        if doc.path != path {
            return; // saved under another name meanwhile
        }
        match result {
            Ok(fingerprint) => {
                // The fingerprint describes the bytes written, even if the
                // user kept typing; those edits stay dirty.
                doc.fingerprint = Some(fingerprint);
                doc.disk_state = DiskState::InSync;
                doc.external = None;
                doc.acknowledged = None;
                doc.text.finish_save(marker);
                if let (Some(key), Some(uri)) = (&doc.service, &doc.uri) {
                    self.services.save_document(key, uri);
                }
                self.debug_document_touched();
                events.push(IdeEvent::Saved(id));
                self.continuous_paths_changed(std::slice::from_ref(&path));
                if !self.documents[&id].is_dirty() {
                    self.history_capture_document(id, "Saved");
                }
                if self.resave.remove(&id)
                    && self.documents.get(&id).is_some_and(OpenDocument::is_dirty)
                    && let Err(err) = self.save_async(id)
                {
                    events.push(IdeEvent::Notice(Notice::Error(err.to_string())));
                }
            }
            Err(err) => {
                self.resave.remove(&id);
                let error = match err {
                    crate::fsio::WriteError::Conflict(external) => {
                        doc.acknowledged = None;
                        doc.external = external;
                        doc.disk_state = match external {
                            Some(ExternalVersion::Missing) => DiskState::DeletedOnDisk,
                            _ => DiskState::ModifiedOnDisk,
                        };
                        SaveError::Conflict { path, external }
                    }
                    crate::fsio::WriteError::Unsafe(reason) => {
                        doc.disk_state = DiskState::ReplacedOnDisk;
                        SaveError::Unsafe { path, reason }
                    }
                    crate::fsio::WriteError::Io(err) => SaveError::Io {
                        path,
                        message: crate::fsio::describe(&err),
                    },
                };
                events.push(IdeEvent::SaveFailed { id, error });
            }
        }
    }

    /// Read a directory of the primary root's explorer tree in the
    /// background.
    pub fn expand_directory(&mut self, node: NodeId) -> Result<(), Busy> {
        let Some(id) = self.roots.first().map(Workspace::id) else {
            return Ok(());
        };
        self.expand_root_directory(id, node)
    }

    /// Read a directory of one root's explorer tree in the background.
    pub fn expand_root_directory(
        &mut self,
        root: crate::workspace::RootId,
        node: NodeId,
    ) -> Result<(), Busy> {
        if let Some(path) = self
            .roots
            .iter()
            .find(|r| r.id() == root)
            .map(|r| r.root().to_path_buf())
            && let Err(error) = self.target_ready(&path)
        {
            self.notices
                .push(Notice::Error(format!("{}: {error}", path.display())));
            return Ok(());
        }
        let Some(workspace) = self.roots.iter_mut().find(|r| r.id() == root) else {
            return Ok(());
        };
        let Some(job) = workspace.tree.begin_expand(node) else {
            return Ok(());
        };
        match self.background.submit(Job::List(job.clone())) {
            Ok(id) => {
                self.jobs.insert(id, PendingJob::List { root, job });
                // Watch before the listing is read, so nothing between the
                // read and the subscription is missed.
                self.watch.invalidate();
                self.reconcile_watches();
                Ok(())
            }
            Err(err) => {
                // Not loading after all; the explorer may ask again.
                if let Some(workspace) = self.roots.iter_mut().find(|r| r.id() == root) {
                    workspace.tree.cancel_expand(&job);
                }
                Err(err)
            }
        }
    }

    /// Re-read every root's explorer tree, in the background. What was
    /// read stays until the new listing is there, so the tree never goes
    /// empty in between and open folders stay open.
    pub fn refresh_tree(&mut self) -> Result<(), Busy> {
        // A listing that is on its way may be from before the change that
        // asks for this.
        let mut again = Vec::new();
        for job in self.jobs.values() {
            if let PendingJob::List { root, job } = job {
                again.push((*root, job.clone()));
            }
        }
        self.cancel_jobs(|job| matches!(job, PendingJob::List { .. }));
        for (root, job) in &again {
            if let Some(workspace) = self.root_mut(*root) {
                workspace.tree.cancel_expand(job);
            }
        }
        let mut loaded = Vec::new();
        for workspace in &self.roots {
            loaded.extend(
                workspace
                    .tree
                    .loaded_folders()
                    .map(|(node, _)| (workspace.id(), node)),
            );
        }
        for (root, node) in &loaded {
            self.refresh_folder(*root, *node);
        }
        let roots: Vec<_> = self.roots.iter().map(|w| (w.id(), w.tree.root())).collect();
        for (root, node) in again
            .iter()
            .map(|(root, job)| (*root, job.node()))
            .chain(roots)
        {
            // Nothing happens for one that is loaded or being read.
            self.expand_root_directory(root, node)?;
        }
        Ok(())
    }

    /// Convert and apply diagnostics. Returns `true` if anything changed.
    /// Store a document's inactive regions (clangd), if they are for its
    /// current text: a late answer for an older version is dropped, and
    /// the next one replaces them.
    fn apply_inactive_regions(
        &mut self,
        key: &ServiceKey,
        uri: &ide_languages::lsp::lsp_types::Uri,
        version: Option<i32>,
        regions: &[ide_languages::lsp::lsp_types::Range],
    ) -> bool {
        let Some(doc) = self
            .documents
            .values_mut()
            .find(|d| d.uri.as_ref() == Some(uri) && d.service.as_ref() == Some(key))
        else {
            return false;
        };
        if version.is_some_and(|v| Some(v) != doc.checked_lsp_version()) {
            return false;
        }
        let text = &doc.text;
        let ranges: Vec<std::ops::Range<usize>> = regions
            .iter()
            .filter_map(|r| {
                let start = text.checked_utf16_to_char(to_utf16(r.start))?;
                let end = text.checked_utf16_to_char(to_utf16(r.end))?;
                (start <= end).then_some(start..end)
            })
            .collect();
        if ranges == doc.inactive {
            return false;
        }
        doc.inactive = ranges;
        let id = doc.id;
        self.mark(crate::invalidations::Invalidation::Diagnostics {
            doc: Some(crate::invalidations::document(id)),
        });
        true
    }

    fn apply_diagnostics(
        &mut self,
        key: &ServiceKey,
        uri: &ide_languages::lsp::lsp_types::Uri,
        version: Option<i32>,
        diagnostics: Vec<ide_languages::lsp::lsp_types::Diagnostic>,
    ) -> bool {
        // Late results from a service the document no longer uses (for
        // example after revoking trust) are dropped.
        let Some(path) = self
            .documents
            .values()
            .find(|d| d.uri.as_ref() == Some(uri) && d.service.as_ref() == Some(key))
            .map(|d| d.path.clone())
        else {
            return false;
        };
        let inspections = self.inspections_for(&path);
        // A server an extension declared is labelled as third-party (PF-014).
        let third_party = self.third_party_label(&key.server_id);
        let relative = match self.owner_root(&path) {
            Some(w) => path.strip_prefix(w.root()).unwrap_or(&path).to_path_buf(),
            None => path,
        };
        let Some(doc) = self
            .documents
            .values_mut()
            .find(|d| d.uri.as_ref() == Some(uri) && d.service.as_ref() == Some(key))
        else {
            return false;
        };
        let freshness = match version {
            Some(v) if v != doc.lsp_version() => return false, // stale
            Some(v) => DiagnosticsFreshness::Versioned {
                version: v,
                mapped: false,
            },
            None => DiagnosticsFreshness::Unversioned,
        };
        let text = &doc.text;
        let mut invalid = 0usize;
        let converted: Vec<DocumentDiagnostic> = diagnostics
            .into_iter()
            .filter_map(|d| {
                let code = d.code.as_ref().map(code_text);
                // The user's profile may change the severity or hide it.
                let severity = inspections.severity(
                    Severity::from_lsp(d.severity),
                    d.source.as_deref(),
                    code.as_deref(),
                    &relative,
                )?;
                // Strict: a range outside the text is reported, not clamped
                // onto some other code.
                let start = text.checked_utf16_to_char(to_utf16(d.range.start));
                let end = text.checked_utf16_to_char(to_utf16(d.range.end));
                match (start, end) {
                    (Some(start), Some(end)) if start <= end => Some(DocumentDiagnostic {
                        range: start..end,
                        severity,
                        message: d.message,
                        source: match &third_party {
                            Some(label) => Some(format!(
                                "{} ({label})",
                                d.source.as_deref().unwrap_or(&key.server_id)
                            )),
                            None => d.source,
                        },
                        code,
                        unnecessary: d.tags.as_ref().is_some_and(|t| {
                            t.contains(&ide_languages::lsp::lsp_types::DiagnosticTag::UNNECESSARY)
                        }),
                    }),
                    _ => {
                        invalid += 1;
                        None
                    }
                }
            })
            .collect();
        if invalid > 0 {
            log::warn!(
                "{}: ignored {invalid} diagnostic(s) with positions outside the document",
                key.server_id
            );
        }
        let id = self
            .documents
            .iter()
            .find(|(_, d)| d.uri.as_ref() == Some(uri) && d.service.as_ref() == Some(key))
            .map(|(id, d)| (*id, self.server_diagnostics_hidden(d.language.as_str())));
        let mut converted = converted;
        if id.is_some_and(|(_, hidden)| hidden) {
            converted.clear();
        }
        let id = id.map(|(id, _)| id);
        if let Some(id) = id {
            // An analyser's diagnostics stay when they are merged.
            self.analysis_merge_into(id, &mut converted);
        }
        let Some(doc) = id.and_then(|id| self.documents.get_mut(&id)) else {
            return false;
        };
        doc.diagnostics = converted;
        doc.diagnostics_freshness = freshness;
        self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
        true
    }

    /// Take what the server last reported about `id` again: it is shown or
    /// hidden differently now. A report about an older text waits for the
    /// server's next one.
    pub(crate) fn show_server_diagnostics_again(&mut self, id: DocumentId) {
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        let (Some(key), Some(uri)) = (doc.service.clone(), doc.uri.clone()) else {
            return;
        };
        let current = doc.lsp_version();
        let (version, stored) = self
            .semantic
            .diagnostics
            .stored(&key.server_id, &doc.path)
            .filter(|(version, _)| version.is_none_or(|v| v == current))
            .unwrap_or((Some(current), Vec::new()));
        self.apply_diagnostics(&key, &uri, version, stored);
    }

    /// Put the caret at an LSP position, if it exists in the document.
    pub(crate) fn reveal(
        &mut self,
        id: DocumentId,
        position: Utf16Position,
        events: &mut Vec<IdeEvent>,
    ) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        match doc.text.checked_utf16_to_char(position) {
            Some(offset) => doc.selection = Selection::caret(offset),
            None => events.push(IdeEvent::Notice(Notice::Warning(format!(
                "The position is outside {}",
                doc.file_name()
            )))),
        }
    }

    /// True while a document's highlights are behind its text.
    pub fn has_pending_syntax(&self) -> bool {
        self.documents.values().any(|d| {
            d.syntax
                .as_ref()
                .is_some_and(|s| !s.is_current(d.revision().0))
        })
    }

    /// The shared ignore and exclusion service.
    pub fn exclusions(&self) -> &crate::exclusions::Exclusions {
        &self.exclusions
    }

    /// Block until the syntax worker has caught up and its results are
    /// applied (tests and headless tools; the UI never calls this).
    /// Returns `false` on timeout.
    pub fn wait_for_syntax(&mut self, timeout: Duration) -> bool {
        self.flush_structured();
        let done = self.syntax.wait_idle(timeout) & self.supporting.structured.wait_idle(timeout);
        self.apply_syntax_updates();
        self.apply_structured_results();
        done
    }

    /// Block until every background file job has finished, applying the
    /// results (tests and headless tools). Returns the resulting events.
    pub fn wait_for_background(&mut self, timeout: Duration) -> Vec<IdeEvent> {
        let events = self.wait_for_background_events(timeout);
        self.log_notice_events(&events);
        events
    }

    fn wait_for_background_events(&mut self, timeout: Duration) -> Vec<IdeEvent> {
        let deadline = Instant::now() + timeout;
        let mut events = Vec::new();
        while self.background.in_flight() > 0 {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let done = self.background.take_blocking(deadline - now);
            let done = self.through_targets(done, &mut events);
            self.apply_job_results(done, &mut events);
        }
        events
    }

    /// Test hook: keep one background worker busy for `duration`, standing
    /// in for a slow disk or network share.
    #[doc(hidden)]
    pub fn occupy_background_for_test(&mut self, duration: Duration) {
        let _ = self.background.submit(Job::Delay(duration));
    }

    /// Test hook: keep the scan worker busy for `duration`, standing in
    /// for a slow search.
    #[doc(hidden)]
    pub fn occupy_scans_for_test(&mut self, duration: Duration) {
        let _ = self.background.submit(Job::DelayScan(duration));
    }

    /// Start an agent listing or search on the scan pool for `call`.
    pub(crate) fn start_agent_scan(
        &mut self,
        call: u64,
        job: crate::ai_tools::ScanJob,
    ) -> Result<(), Busy> {
        self.cancel_agent_scan(call);
        let flag = job.cancel_flag();
        let id = self.background.submit(Job::AgentScan(job))?;
        self.jobs.insert(
            id,
            PendingJob::AgentScan {
                call,
                epoch: self.permission_epoch,
            },
        );
        self.agent_scans.running.insert(call, (id, flag));
        Ok(())
    }

    /// The finished scan for `call`, once.
    pub(crate) fn take_agent_scan(
        &mut self,
        call: u64,
    ) -> Option<Result<ide_ai::tools::ToolOutput, ide_ai::tools::ToolError>> {
        self.agent_scans.done.remove(&call)
    }

    /// Stop a scan: skipped if not started, told to stop if running. Its
    /// result is dropped.
    pub(crate) fn cancel_agent_scan(&mut self, call: u64) {
        self.agent_scans.done.remove(&call);
        if let Some((id, flag)) = self.agent_scans.running.remove(&call) {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
            self.background.cancel(id);
        }
    }

    /// Stop every running scan after a workspace or permission change.
    /// Each call gets a stale error (a host still polling learns why), and
    /// finished results not yet taken are replaced by it too.
    fn cancel_agent_scans(&mut self) {
        let calls: Vec<u64> = self
            .agent_scans
            .running
            .keys()
            .chain(self.agent_scans.done.keys())
            .copied()
            .collect();
        for call in calls {
            self.cancel_agent_scan(call);
            self.agent_scans.done.insert(
                call,
                Err(ide_ai::tools::ToolError::new(
                    ide_ai::tools::ToolErrorKind::Stale,
                    "the workspace or its permissions changed during the scan",
                )),
            );
        }
    }

    /// Agent scans started and not yet finished.
    pub fn agent_scans_running(&self) -> usize {
        self.agent_scans.running.len()
    }

    /// Bytes held by background writes (saves, recovery) and reserved by
    /// background reads whose results were not yet applied.
    pub fn background_bytes(&self) -> (usize, usize) {
        self.background.held_bytes()
    }

    /// Background file jobs not yet finished and applied.
    pub fn background_jobs(&self) -> usize {
        self.background.in_flight()
    }

    /// When `poll` next needs to run for timers (idle eviction, restarts).
    pub fn next_wakeup(&self) -> Option<Instant> {
        [
            self.services.next_deadline(),
            self.semantics_deadline(),
            self.reclaim_deadline(),
            self.debug.next_deadline(),
            self.recovery_deadline(),
            self.scratchpads_deadline(),
            self.watch.next_deadline(),
            self.vcs.next_deadline(),
            self.service_connections.next_deadline(),
            self.run_sessions_deadline(),
            self.ai
                .as_ref()
                .and_then(|ai| ai.next_deadline(Instant::now())),
            self.agent_sessions_deadline(),
            self.analysis_deadline(),
            self.gherkin_deadline(),
            self.localization_deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    // ---- AI session (PF-015) ----------------------------------------------

    /// The AI session the core owns: frontends read its state here.
    pub fn ai(&self) -> &crate::ai_session::AiSession {
        self.ai.as_deref().expect("the AI session is lent out")
    }

    /// The AI session, for intents that need no other core state.
    pub fn ai_mut(&mut self) -> &mut crate::ai_session::AiSession {
        self.mark(crate::invalidations::Invalidation::Ai);
        self.ai.as_deref_mut().expect("the AI session is lent out")
    }

    /// Give the agent run the registry's current tools (agent session
    /// operations come and go with the sessions). Skipped while the AI
    /// session is lent out; the next change refreshes it.
    pub(crate) fn refresh_agent_run_tools(&mut self) {
        let tools = self.capabilities.registry.tools();
        if let Some(ai) = self.ai.as_mut() {
            ai.set_agent_tools(tools);
        }
    }

    /// Run an intent that needs the session and the core together (the
    /// session acts through the core's checked interfaces). Marks the AI
    /// invalidation when the session's state moved.
    pub fn with_ai<R>(
        &mut self,
        f: impl FnOnce(&mut crate::ai_session::AiSession, &mut Ide) -> R,
    ) -> R {
        let mut ai = self.ai.take().expect("the AI session is lent out");
        let before = ai.version();
        let result = f(&mut ai, self);
        if ai.version() != before {
            self.mark(crate::invalidations::Invalidation::Ai);
        }
        self.ai = Some(ai);
        result
    }

    /// What the AI session produced since the last call: notices and
    /// proposals to open for review.
    pub fn take_ai_outputs(&mut self) -> Vec<crate::ai_session::AiOutput> {
        self.ai
            .as_deref_mut()
            .map(crate::ai_session::AiSession::take_outputs)
            .unwrap_or_default()
    }

    fn ai_tick(&mut self, now: Instant) {
        if self.ai.as_ref().is_some_and(|ai| ai.idle()) {
            // A run stopped while it waited for the person leaves the
            // session idle; its summary is still written.
            self.write_run_endings();
            return;
        }
        self.with_ai(|ai, ide| ai.poll_owned(ide, now));
        self.write_run_endings();
    }

    /// Which sources want a wakeup, and why (tests and diagnostics).
    #[doc(hidden)]
    pub fn wakeup_reasons(&self) -> Vec<String> {
        let mut reasons = Vec::new();
        for (name, due) in [
            ("services", self.services.next_deadline()),
            ("semantics", self.semantics_deadline()),
            ("memory for servers", self.reclaim_deadline()),
            ("debug", self.debug.next_deadline()),
            ("recovery", self.recovery_deadline()),
            ("vcs", self.vcs.next_deadline()),
            ("agent sessions", self.agent_sessions_deadline()),
            ("analysis leases", self.analysis_deadline()),
        ] {
            if let Some(due) = due {
                reasons.push(format!(
                    "{name}: in {:?}",
                    due.saturating_duration_since(Instant::now())
                ));
            }
        }
        reasons.extend(self.watch.wakeup_reason());
        reasons
    }

    // ---- commands, themes, extensions -----------------------------------------

    /// Run a command after checking its contexts and permission. The
    /// caller reports where it was invoked (`selection`, the Explorer);
    /// the workspace, trust and active editor are the core's own facts.
    pub fn execute_command_in(
        &mut self,
        id: &str,
        active: Option<DocumentId>,
        reported: crate::commands::CommandState,
    ) -> Result<CommandOutcome, String> {
        let state = self.command_state(active, reported);
        self.dispatch(&crate::access::user(), id, active, Some(&state), None)
    }

    /// A context menu for the person, with availability judged on the
    /// core's own facts (workspace, trust, active editor) plus what the
    /// frontend reports (selection, Explorer item), exactly as
    /// [`Ide::execute_command_in`] judges the chosen entry.
    pub fn context_menu(
        &self,
        location: crate::commands::MenuLocation,
        active: Option<DocumentId>,
        reported: crate::commands::CommandState,
    ) -> Vec<crate::commands::MenuItem> {
        self.commands
            .context_menu(location, &self.command_state(active, reported))
    }

    fn command_state(
        &self,
        active: Option<DocumentId>,
        reported: crate::commands::CommandState,
    ) -> crate::commands::CommandState {
        crate::commands::CommandState {
            workspace: !self.roots.is_empty(),
            // The folder of the active document decides (multi-root),
            // else the first folder.
            trusted: active
                .and_then(|d| self.documents.get(&d))
                .and_then(|d| self.owner_root(&d.path))
                .or_else(|| self.workspace())
                .is_some_and(|ws| ws.trust().is_trusted()),
            editor: active.is_some_and(|d| self.documents.contains_key(&d)),
            selection: reported.selection && active.is_some(),
            explorer_file: reported.explorer_file,
            explorer_folder: reported.explorer_folder,
        }
    }

    pub fn execute_command(
        &mut self,
        id: &str,
        active: Option<DocumentId>,
    ) -> Result<CommandOutcome, String> {
        self.execute_command_as(&crate::access::user(), id, active)
    }

    /// The access class of a registered command. A native or declarative
    /// one that runs or starts tools is a privileged process step in a
    /// trusted folder; a frontend command is never privileged (the trusted
    /// folder stays its precondition, and what it leads to is checked
    /// where it happens); the rest are commands.
    pub fn command_class(&self, id: &str) -> Option<crate::access::AccessClass> {
        use crate::access::{AccessClass, Privilege};
        let descriptor = self.commands.get(id)?;
        Some(match (&descriptor.handler, descriptor.meta.permission) {
            (CommandHandler::Frontend, _) => AccessClass::Command,
            // A built-in that starts processes (Run, Debug, Rerun of a run
            // configuration) is the person's own request: the trusted
            // folder is its precondition and the step it starts (a task,
            // a debug session) has its own check, as for a frontend's.
            (CommandHandler::Native(_), crate::commands::CommandPermission::Trusted)
                if descriptor.source == crate::commands::CommandSource::BuiltIn =>
            {
                AccessClass::Command
            }
            (_, crate::commands::CommandPermission::Trusted) => {
                AccessClass::Privileged(Privilege::Process)
            }
            (_, crate::commands::CommandPermission::None) => AccessClass::Command,
        })
    }

    /// Run command `id` for `cx` (the user, or a caller passing its
    /// context on). Goes through the access check first.
    pub fn execute_command_as(
        &mut self,
        cx: &crate::access::CallContext,
        id: &str,
        active: Option<DocumentId>,
    ) -> Result<CommandOutcome, String> {
        self.dispatch(cx, id, active, None, None)
    }

    /// Dispatch `id` on a subject the core resolved
    /// ([`Ide::execute_command_on`]).
    pub(crate) fn dispatch_on(
        &mut self,
        cx: &crate::access::CallContext,
        id: &str,
        subject: &crate::subjects::Subject,
    ) -> Result<CommandOutcome, String> {
        let state = self.command_state(None, crate::commands::CommandState::default());
        self.dispatch(cx, id, None, Some(&state), Some(subject))
    }

    /// The one dispatch path (PF-007): look up, check access, check
    /// enablement when the caller reported where it was invoked, invoke
    /// the handler. Counted per origin.
    fn dispatch(
        &mut self,
        cx: &crate::access::CallContext,
        id: &str,
        active: Option<DocumentId>,
        state: Option<&crate::commands::CommandState>,
        subject: Option<&crate::subjects::Subject>,
    ) -> Result<CommandOutcome, String> {
        use crate::commands::Counter;
        let Some(descriptor) = self.commands.get(id) else {
            return Err(format!("unknown command `{id}`"));
        };
        let subject_kind = descriptor.meta.subject;
        let handler = descriptor.handler.clone();
        let needs_trust = descriptor.meta.permission == crate::commands::CommandPermission::Trusted;
        let source = descriptor.source.clone();
        self.commands.count(id, Counter::Invocation);
        if let Some(state) = state
            && let crate::commands::Availability::Unavailable(why) =
                self.commands.availability(id, state)
        {
            self.commands.count(id, Counter::Denial);
            return Err(why);
        }
        {
            use crate::access::{AccessClass, Request, reason};
            let class = self.command_class(id).unwrap_or(AccessClass::Command);
            let path = active
                .and_then(|d| self.documents.get(&d))
                .map(|d| d.path.clone())
                .filter(|p| self.owner_root(p).is_some());
            // For an agent caller in an agent session, a command with an
            // agent operation descriptor is that operation on the resource
            // it names; any other command, and every command outside a
            // session, stays a command (denied to agents).
            let agent = cx.agent_session().is_some()
                && cx
                    .chain()
                    .any(|c| matches!(c, crate::access::Caller::Agent { .. }));
            let operation = agent
                .then(|| self.commands.get(id).and_then(|d| d.meta.agent))
                .flatten();
            let target = operation.and_then(|op| match op.target {
                crate::commands::AgentTarget::FocusedDebugSession => self
                    .debug
                    .focused()
                    .map(|a| crate::agent_sessions::OwnedResource::DebugSession(a.id)),
            });
            let class = match operation {
                Some(_) => AccessClass::Privileged(crate::access::Privilege::DebuggerControl),
                None => class,
            };
            let mut request = Request::new(class);
            if let Some(path) = path.as_deref() {
                request = request.at(path);
            }
            if needs_trust {
                request = request.needs(Permission::WorkspaceExecution);
            }
            if let Some(op) = operation {
                request = request.agent_operation(op.class);
            }
            if let Some(target) = &target {
                request = request.acting_on(target);
            }
            let decided = if cx.agent_session().is_some() {
                self.agent_call(cx, request, id)
            } else {
                self.check(cx, request)
            };
            if let Err(err) = decided {
                self.commands.count(id, Counter::Denial);
                return Err(reason(&err));
            }
        }
        // A command that runs on a subject runs only on one the core
        // resolved (ADR 0080 decision 4), never without one. Checked after
        // access, so a caller that may not run it learns nothing more.
        if let Some(kind) = subject_kind
            && subject.is_none_or(|s| s.kind() != kind)
        {
            self.commands.count(id, Counter::Denial);
            return Err(format!("run it from the menu of {}", kind.label()));
        }
        let result = match handler {
            CommandHandler::Native(native) => (native.run)(
                self,
                &crate::commands::NativeCall {
                    id,
                    active,
                    cx,
                    subject,
                },
            )
            .map(|()| CommandOutcome::Done),
            CommandHandler::Declarative(action) => {
                // Invoking an extension's command wakes it (PF-013).
                if let crate::commands::CommandSource::Extension(extension) = &source
                    && let Some(local) = self
                        .commands
                        .get(id)
                        .and_then(|d| d.id.strip_prefix(&format!("{extension}/")))
                        .map(str::to_owned)
                {
                    self.activate_extensions(
                        &ide_extensions::ActivationEvent::Command(local),
                        Some(extension),
                    );
                }
                self.run_declarative(action, &source, active)
            }
            CommandHandler::Frontend => Ok(CommandOutcome::NotHandledByCore),
            CommandHandler::Endpoint => Err(format!(
                "`{id}` needs an extension runtime this build does not have"
            )),
        };
        if result.is_err() {
            self.commands.count(id, Counter::Failure);
        }
        result
    }

    fn run_declarative(
        &mut self,
        action: CommandAction,
        source: &crate::commands::CommandSource,
        active: Option<DocumentId>,
    ) -> Result<CommandOutcome, String> {
        match action {
            CommandAction::InsertText(text) => {
                let doc = active.ok_or("open a document first")?;
                self.edit(doc, EditCommand::Insert(text));
            }
            CommandAction::InsertComment(text) => {
                let doc = active.ok_or("open a document first")?;
                self.insert_comment(doc, &text)?;
            }
            CommandAction::SetEditorTheme(theme) => {
                let qualified = if theme.contains('/') || theme.starts_with("builtin.") {
                    theme
                } else {
                    let extension = match source {
                        crate::commands::CommandSource::Extension(ext) => ext.clone(),
                        _ => String::new(),
                    };
                    format!("{extension}/{theme}")
                };
                self.set_theme(&qualified)?;
            }
            // The window shows it: [`extension_surfaces::opens`].
            CommandAction::OpenView(_) | CommandAction::OpenTab(_) => {
                return Ok(CommandOutcome::NotHandledByCore);
            }
            CommandAction::Call(name) => match source {
                crate::commands::CommandSource::Extension(extension) => {
                    self.call_module_command(extension, &name, active)?;
                }
                _ => return Err("only an extension has code to call".into()),
            },
        }
        Ok(CommandOutcome::Done)
    }

    /// Register commands through the public path (a frontend's local
    /// commands, a first-party registrant). Each is refused on its own;
    /// the keymap is rebuilt once and `Registry{Commands}` marked when any
    /// registered.
    pub fn register_commands(
        &mut self,
        commands: impl IntoIterator<Item = crate::commands::CommandDescriptor>,
    ) -> Vec<crate::commands::RegisterError> {
        let mut refused = Vec::new();
        let mut added = false;
        for command in commands {
            match self.commands.register(command) {
                Ok(()) => added = true,
                Err(err) => refused.push(err),
            }
        }
        if added {
            self.commands_changed();
        }
        refused
    }

    /// Remove a command `origin` registered. Built-ins stay.
    pub fn unregister_command(
        &mut self,
        id: &str,
        origin: &crate::commands::CommandSource,
    ) -> bool {
        let removed = self.commands.unregister(id, origin);
        if removed {
            self.commands_changed();
        }
        removed
    }

    fn commands_changed(&mut self) {
        let base = self
            .active_keymap()
            .map(|k| (k.label.as_str(), &k.bindings));
        let (keymap, _) = crate::keybindings::Keymap::build_layered(
            &self.settings.keybindings,
            &self.commands.contributed_defaults(),
            base,
            |id| self.commands.get(id).is_some(),
        );
        self.commands.apply_keymap(&keymap);
        self.keymap = keymap;
        self.mark(crate::invalidations::Invalidation::Registry {
            registry: crate::invalidations::RegistryKind::Commands,
        });
        // A contributed status item may have been waiting for its command.
        if (self.extensions.records().iter())
            .filter_map(|r| r.manifest.as_ref())
            .any(|m| {
                m.contributes
                    .status_items
                    .iter()
                    .any(|s| s.command.is_some())
            })
        {
            let contributions = self.extensions.active_contributions();
            self.sync_extension_surfaces(&contributions);
        }
    }

    fn use_theme(&mut self, theme: Theme) {
        self.appearance
            .set_theme_contrast(theme.high_contrast, &self.languages);
        self.theme = theme;
    }

    pub fn set_theme(&mut self, id: &str) -> Result<(), String> {
        let id = id.to_owned();
        let id = id.as_str();
        let theme = self
            .themes
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .ok_or_else(|| format!("theme `{id}` is not available"))?;
        self.use_theme(theme);
        self.settings.theme = None;
        self.settings.appearance.color_theme = Some(id.to_owned());
        let slots = self
            .appearance
            .set_settings(self.settings.appearance.clone(), &self.languages);
        self.persist_settings();
        for slot in slots {
            self.mark(crate::invalidations::Invalidation::Appearance { slot });
        }
        Ok(())
    }

    /// Icon packs, the colour theme and the icon look (ADR 0065).
    pub fn appearance(&self) -> &crate::appearance::Appearance {
        &self.appearance
    }

    /// Replace the `[appearance]` settings and save them. A colour theme
    /// that is not available is refused; an icon pack that is not
    /// installed is kept as the choice and its slot uses the built-in
    /// pack (see [`crate::appearance::Appearance::diagnostics`]).
    pub fn set_appearance(
        &mut self,
        settings: crate::appearance::AppearanceSettings,
    ) -> Result<(), String> {
        settings.overrides.check_colours()?;
        crate::fonts::check(&settings)?;
        // A choice kept while its extension is off stands in nobody's way.
        let kept = settings.color_theme == self.settings.appearance.color_theme;
        let theme = match &settings.color_theme {
            Some(id) if kept && !self.themes.iter().any(|t| t.id == *id) => None,
            Some(id) => {
                let id = id.to_owned();
                Some(
                    self.themes
                        .iter()
                        .find(|t| t.id == id)
                        .cloned()
                        .ok_or_else(|| format!("theme `{id}` is not available"))?,
                )
            }
            None => self
                .themes
                .iter()
                .find(|t| t.id == self.profile.theme)
                .cloned(),
        };
        let slots = self
            .appearance
            .set_settings(settings.clone(), &self.languages);
        self.settings.appearance = settings;
        self.settings.theme = None;
        if let Some(theme) = theme {
            self.use_theme(theme);
        }
        self.persist_settings();
        self.icon_packs_tick();
        for slot in slots {
            self.mark(crate::invalidations::Invalidation::Appearance { slot });
        }
        Ok(())
    }

    /// The fonts to draw with.
    pub fn fonts(&self) -> crate::fonts::Fonts {
        crate::fonts::Fonts::resolve(&self.settings, self.appearance.font_profile())
    }

    /// `settings` with everything the bundle `id` chooses, and what of it
    /// is not there: those slots stay as they are.
    pub fn with_appearance_bundle(
        &self,
        id: &str,
        settings: &crate::appearance::AppearanceSettings,
    ) -> Result<(crate::appearance::AppearanceSettings, Vec<String>), String> {
        use crate::appearance::builtin_pack;
        use ide_contracts::appearance::Slot;
        let bundle = self
            .appearance
            .bundles()
            .iter()
            .find(|b| b.id == id)
            .ok_or_else(|| format!("appearance bundle `{id}` is not available"))?;
        let mut settings = settings.clone();
        let mut missing = Vec::new();
        for (slot, choice) in &bundle.choices {
            let there = choice == builtin_pack(*slot)
                || match slot {
                    Slot::ColorTheme => self.themes.iter().any(|t| t.id == *choice),
                    Slot::Typography => self
                        .appearance
                        .font_profiles()
                        .iter()
                        .any(|p| p.id == *choice),
                    _ => self
                        .appearance
                        .icon_packs()
                        .iter()
                        .any(|p| p.id == *choice && p.slots.contains(slot)),
                };
            if there {
                settings.select(*slot, choice.clone());
            } else {
                missing.push(format!(
                    "{}: `{choice}` is not installed or its extension is off",
                    slot.as_str()
                ));
            }
        }
        Ok((settings, missing))
    }

    /// Clear `[appearance]`: built-in packs and the profile's theme.
    pub fn restore_appearance_defaults(&mut self) -> Result<(), String> {
        self.set_appearance(crate::appearance::AppearanceSettings::default())
    }

    /// What the file or folder at `path` is, from the facts the core
    /// holds: its language, exclusions, version control attributes and
    /// the language modules' classification rules. Project, framework and
    /// symbol facts come from their subsystems ([`crate::appearance::Facts`]).
    pub fn classify_path(
        &self,
        path: &std::path::Path,
        is_dir: bool,
    ) -> ide_contracts::appearance::Classification {
        use ide_contracts::appearance::ItemKind;
        let root = self
            .roots
            .iter()
            .map(Workspace::root)
            .filter(|r| path.starts_with(r))
            .max_by_key(|r| r.components().count());
        let kind = match (is_dir, root) {
            (true, Some(r)) if r == path => ItemKind::Root,
            (true, _) => ItemKind::Folder,
            (false, _) if path.is_symlink() => ItemKind::Symlink,
            (false, _) => ItemKind::File,
        };
        let relative = root
            .and_then(|r| path.strip_prefix(r).ok())
            .filter(|r| !r.as_os_str().is_empty())
            .unwrap_or(path);
        let language = (!is_dir).then(|| self.languages.detect(path).id.as_str());
        let status = self.exclusions.status(path, is_dir);
        let generated = !is_dir && self.exclusions.generated(path);
        // Output folders count when excluded from indexing or ignored by
        // version control.
        let excluded = status.excluded || status.ignored();
        let mut facts =
            crate::appearance::path_facts(kind, relative, language, excluded, generated);
        if root.is_none() {
            // Folder rules look only inside a root.
            facts.path = path.file_name().map(std::path::Path::new);
        }
        self.appearance.classify(&facts)
    }

    /// Switch between the built-in light and dark themes; a high contrast
    /// theme gives way to the other high contrast theme.
    pub fn toggle_theme(&mut self) {
        let next = match (self.theme.variant(), self.theme.high_contrast) {
            (ThemeVariant::Dark, false) => theme::BUILTIN_LIGHT,
            (ThemeVariant::Light, false) => theme::BUILTIN_DARK,
            (ThemeVariant::Dark, true) => theme::BUILTIN_HIGH_CONTRAST_LIGHT,
            (ThemeVariant::Light, true) => theme::BUILTIN_HIGH_CONTRAST_DARK,
        };
        let _ = self.set_theme(next);
    }

    /// Enable or disable an extension. Disabling deactivates it and
    /// removes everything it registered; enabling lists it again, and it
    /// activates on its events. An extension that asks for permissions
    /// stays waiting until [`Ide::grant_extension`].
    /// Enable or disable `id`. Disabling here is the confirmed path: it
    /// applies the disable plan (EM-008), stopping the work the extension
    /// owns; dependents are not disabled and fail for the missing
    /// requirement. Frontends show [`Ide::extension_disable_plan`] first
    /// and call [`Ide::disable_extension`] with the person's answer.
    pub fn set_extension_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        if !enabled {
            let plan = self.extension_disable_plan(id)?;
            return self.apply_disable(&plan, false, true).map(|_| ());
        }
        let id = id.to_owned();
        if self.extensions.set_enabled(&id, enabled)? {
            self.record_enablement(&id, enabled);
            self.persist_settings();
            self.extensions_changed();
        }
        Ok(())
    }

    fn persist_settings(&mut self) {
        if let Err(err) = self.settings.save(&self.paths.settings()) {
            self.notices.push(Notice::Error(err.to_string()));
        }
    }

    /// Recompute languages, themes, decorations, commands and settings from
    /// the active extensions, then move open documents to their new
    /// languages and stop language work no active language owns.
    fn rebuild_contributions(&mut self) {
        // The deprecated alias reads as the extension's enablement.
        self.settings.editor.rainbow_brackets = self
            .extensions
            .get(crate::config::RAINBOW_BRACKETS)
            .is_some_and(ide_extensions::ExtensionRecord::is_enabled);
        let contributions = self.extensions.active_contributions();
        let declared = self.register_declared_adapters(&contributions);

        let mut languages = self.base_languages.clone();
        for contributed in &contributions.languages {
            let item = &contributed.item;
            let warn = |notices: &mut Vec<Notice>, message: String| {
                notices.push(Notice::Warning(format!(
                    "{}: language `{}`: {message}",
                    contributed.extension_id, item.id
                )));
            };
            let grammar = match item
                .grammar
                .as_deref()
                .map(|g| (g, GrammarId::from_name(g)))
            {
                Some((name, None)) => {
                    warn(&mut self.notices, format!("unknown grammar `{name}`"));
                    None
                }
                Some((_, grammar)) => grammar,
                None => None,
            };
            let contract = item.provider_contract.unwrap_or(1);
            if contract > PROVIDER_CONTRACT_VERSION {
                warn(
                    &mut self.notices,
                    format!(
                        "needs provider contract {contract}, this build provides {PROVIDER_CONTRACT_VERSION}"
                    ),
                );
                continue;
            }
            // Provider references come from the extension's capability
            // bindings: format 2 `providers` migrated, plus format 3
            // `sorite.language.*` bindings naming this language.
            let mut references = std::collections::BTreeMap::new();
            let mut newer = None;
            for binding in contributions.capabilities.iter().filter(|b| {
                b.extension_id == contributed.extension_id && b.item.languages.contains(&item.id)
            }) {
                let Some(role) = role_of_contract(&binding.item.contract) else {
                    continue;
                };
                if binding.item.version > PROVIDER_CONTRACT_VERSION {
                    newer = Some(binding.item.version);
                }
                if references
                    .insert(role, binding.item.provider.clone())
                    .is_some_and(|old| old != binding.item.provider)
                {
                    warn(
                        &mut self.notices,
                        format!(
                            "two {} providers; using `{}`",
                            role.label(),
                            binding.item.provider
                        ),
                    );
                }
            }
            if let Some(version) = newer {
                warn(
                    &mut self.notices,
                    format!(
                        "needs provider contract {version}, this build provides {PROVIDER_CONTRACT_VERSION}"
                    ),
                );
                continue;
            }
            // Adapters this extension declares for this language (PF-014);
            // a binding to a compiled-in provider wins.
            for ((extension, language, role), id) in &declared {
                if *extension == contributed.extension_id && *language == item.id {
                    references.entry(*role).or_insert_with(|| id.to_string());
                }
            }
            let providers = match self.providers.resolve(&references) {
                Ok(providers) => providers,
                Err(err) => {
                    // Isolated: this language is skipped, others load.
                    warn(&mut self.notices, err.to_string());
                    continue;
                }
            };
            let mut providers = providers;
            if let Some(id) = self.experimental_choice(&providers) {
                providers.by_role.insert(ProviderRole::Semantic, id);
            }
            let server = match providers.get(ProviderRole::Semantic) {
                Some(id) => match self.providers.get(id).map(|p| p.semantic()) {
                    Some(Ok(config)) => Some(config.server),
                    Some(Err(err)) => {
                        warn(&mut self.notices, err.to_string());
                        None
                    }
                    None => None,
                },
                None => None,
            };
            let definition = LanguageDefinition {
                id: LanguageId::new(&item.id),
                name: item.name.clone(),
                extensions: item.extensions.clone(),
                file_names: item.file_names.clone(),
                grammar,
                server,
                providers,
                source: DefinitionSource::Extension(contributed.extension_id.clone()),
                icon: item.icon(),
                classify: item.classify_rules(),
                comments: item
                    .comment_tokens()
                    .map(|(line, block)| ide_languages::CommentSyntax { line, block }),
            };
            if let Err(err) = languages.register(definition) {
                self.notices.push(Notice::Warning(format!(
                    "{}: {err}",
                    contributed.extension_id
                )));
            }
        }
        for (language, server) in &self.server_overrides {
            languages.set_server(language, server.clone());
        }
        let providers_changed = provider_set(&self.languages) != provider_set(&languages);
        self.languages = languages;
        self.symbol_index_languages_changed();
        self.settings_contributions = contributions.settings.clone();
        self.capability_states = self.capability_states_of(&contributions);
        if providers_changed {
            self.providers_generation += 1;
            if !matches!(self.projects, ProjectsState::NotRequested) {
                self.cancel_discovery();
                // Re-run with the new providers; lazily requested before.
                let _ = self.request_projects();
            }
        }
        self.bind_highlighters();
        self.apply_language_changes();
        // Language badges, ids and classification rules; icon packs.
        self.appearance
            .set_offers(self.icon_pack_offers(&contributions));
        self.appearance.set_profiles(
            contributions
                .typography
                .iter()
                .map(crate::fonts::FontProfile::from_contribution)
                .collect(),
            contributions
                .appearance_bundles
                .iter()
                .map(crate::fonts::Bundle::from_contribution)
                .collect(),
        );
        self.appearance.rebuild(&self.languages);
        self.icon_packs_tick();
        self.mark(crate::invalidations::Invalidation::Appearance { slot: None });

        let mut themes = Vec::from(theme::builtins());
        let editor_only = contributions
            .themes
            .iter()
            .map(|c| (&c.extension_id, theme::from_contribution(c)));
        let whole = contributions
            .color_themes
            .iter()
            .map(|c| (&c.extension_id, theme::from_color_theme(c)));
        for (extension, (theme, unused)) in editor_only.chain(whole) {
            if !unused.is_empty() {
                self.notices.push(Notice::Warning(format!(
                    "{extension}: ignored theme keys {}",
                    unused.join(", ")
                )));
            }
            themes.push(theme);
        }
        self.themes = themes;
        let wanted = self
            .settings
            .color_theme()
            .map(|t| t.to_owned())
            .unwrap_or_else(|| self.profile.theme.clone());
        let theme = self
            .themes
            .iter()
            .find(|t| t.id == wanted)
            .or_else(|| self.themes.iter().find(|t| t.id == self.profile.theme))
            .cloned()
            .unwrap_or_else(theme::builtin_dark);
        self.use_theme(theme);

        let mut patterns = Vec::new();
        for contributed in &contributions.decorations {
            match PatternDecorationProvider::from_contribution(contributed) {
                Ok(provider) => patterns.push(provider),
                Err(err) => self.notices.push(Notice::Warning(format!(
                    "{}: {err}",
                    contributed.extension_id
                ))),
            }
        }
        self.decorations.set_patterns(patterns);
        let computed: Vec<String> = self
            .capability_states
            .iter()
            .filter(|c| {
                c.binding.contract == crate::decorations::CONTRACT
                    && c.status == BindingStatus::Available
            })
            .map(|c| c.binding.provider.clone())
            .collect();
        if self.decorations.bind(&computed) {
            if !self.decorations.reads_requirements() {
                self.dependencies.drop_lens();
            }
            if !self.decorations.reads_pictures() {
                self.pictures.clear();
                self.icon_images.drop_texts();
            }
            self.mark(crate::invalidations::Invalidation::Decorations { doc: None });
        }
        self.follow_extension_data(&contributions);
        self.commands.set_extension_commands(&contributions);
        self.rebuild_keymap();
        // After the commands their rows and items name.
        self.sync_extension_surfaces(&contributions);
        self.mark(crate::invalidations::Invalidation::Registry {
            registry: crate::invalidations::RegistryKind::Commands,
        });
    }

    /// Capability bindings of the active extensions: available, or why
    /// not (a contract this build does not implement yet, a newer version,
    /// an unknown provider).
    pub fn capability_states(&self) -> &[CapabilityState] {
        &self.capability_states
    }

    fn capability_states_of(&self, contributions: &ActiveContributions) -> Vec<CapabilityState> {
        contributions
            .capabilities
            .iter()
            .map(|b| {
                let mut status = b.item.status();
                if status == BindingStatus::Available {
                    status = match role_of_contract(&b.item.contract) {
                        Some(role) => {
                            let own_language = contributions.languages.iter().any(|l| {
                                l.extension_id == b.extension_id
                                    && b.item.languages.contains(&l.item.id)
                            });
                            match ProviderId::parse(&b.item.provider)
                                .ok()
                                .and_then(|id| self.providers.get(&id).cloned())
                            {
                                _ if !own_language => BindingStatus::Unsupported(
                                    "language roles apply to languages the same extension contributes".into(),
                                ),
                                None => BindingStatus::Unsupported(format!(
                                    "unknown provider `{}`",
                                    b.item.provider
                                )),
                                Some(p) if !p.roles().contains(&role) => {
                                    BindingStatus::Unsupported(format!(
                                        "`{}` does not offer {}",
                                        b.item.provider,
                                        role.label()
                                    ))
                                }
                                Some(_) => BindingStatus::Available,
                            }
                        }
                        None if b.item.contract.starts_with("sorite.vcs.") => {
                            // A compiled-in provider bound by its own
                            // bundled extension (EM-009) that offers the
                            // contract.
                            let own = b
                                .item
                                .provider
                                .split_once('/')
                                .is_some_and(|(e, _)| e == b.extension_id);
                            let bound = crate::vcs::BOUND_PROVIDERS
                                .iter()
                                .find(|(p, _)| *p == b.item.provider)
                                .map(|(_, own_id)| *own_id);
                            match bound.and_then(|id| self.vcs_provider_offer(id)) {
                                _ if !own => BindingStatus::Unsupported(
                                    "a version control provider is bound by its own extension"
                                        .into(),
                                ),
                                None => BindingStatus::Unsupported(format!(
                                    "unknown version control provider `{}`",
                                    b.item.provider
                                )),
                                Some(contracts) if !contracts.contains(&b.item.contract.as_str()) => {
                                    BindingStatus::Unsupported(format!(
                                        "`{}` does not offer {}",
                                        b.item.provider, b.item.contract
                                    ))
                                }
                                Some(_) => BindingStatus::Available,
                            }
                        }
                        None if b.item.contract == crate::ai_providers::MODELS_CONTRACT => {
                            match self.ai_models_binding_problem(&b.extension_id, &b.item.provider)
                            {
                                Some(why) => BindingStatus::Unsupported(why),
                                None => BindingStatus::Available,
                            }
                        }
                        None if b.item.contract == crate::decorations::CONTRACT
                            && b.item.version >= 2 =>
                        {
                            let own = b
                                .item
                                .provider
                                .split_once('/')
                                .is_some_and(|(e, _)| e == b.extension_id);
                            if !own {
                                BindingStatus::Unsupported(
                                    "a decoration provider is bound by its own extension".into(),
                                )
                            } else if self.decorations.is_available(&b.item.provider, b.item.version) {
                                BindingStatus::Available
                            } else {
                                BindingStatus::Unsupported(format!(
                                    "unknown decoration provider `{}`",
                                    b.item.provider
                                ))
                            }
                        }
                        None => BindingStatus::Unsupported(
                            "contributed declaratively in the manifest, not by a provider".into(),
                        ),
                    };
                }
                CapabilityState {
                    extension: b.extension_id.clone(),
                    binding: b.item.clone(),
                    status,
                }
            })
            .collect()
    }

    /// Effective shortcuts from the defaults and `[keybindings]`.
    pub fn keymap(&self) -> &crate::keybindings::Keymap {
        &self.keymap
    }

    /// Set the person's key for `command` in `[keybindings]` and save the
    /// settings: `Some(chord)` binds it (taking the chord from any other
    /// command), `Some("")` removes the command's default key, `None` drops
    /// the override so the default comes back. The keymap is rebuilt, with
    /// the usual notices for conflicts.
    pub fn set_keybinding(&mut self, command: &str, chord: Option<&str>) -> Result<(), String> {
        if self.commands.get(command).is_none() {
            return Err(format!("unknown command `{command}`"));
        }
        let bindings = &mut self.settings.keybindings;
        match chord.map(str::trim) {
            None => {
                if bindings.remove(command).is_none() {
                    return Ok(());
                }
            }
            Some(text) => {
                let text = if text.is_empty() {
                    String::new()
                } else {
                    if text.len() > MAX_CHORD_BYTES {
                        return Err("the key is too long".into());
                    }
                    crate::keybindings::KeyChord::parse(text)?.to_string()
                };
                if bindings.len() >= MAX_KEYBINDINGS && !bindings.contains_key(command) {
                    return Err("too many key bindings".into());
                }
                bindings.insert(command.to_owned(), text);
            }
        }
        self.persist_settings();
        self.rebuild_keymap();
        self.mark(crate::invalidations::Invalidation::Registry {
            registry: crate::invalidations::RegistryKind::Commands,
        });
        Ok(())
    }

    /// Base keymaps the enabled extensions contribute.
    pub fn keymaps(&self) -> &[crate::keybindings::BaseKeymap] {
        self.commands.keymaps()
    }

    /// The `keymap` setting, whether or not that keymap is available.
    pub fn selected_keymap(&self) -> Option<&str> {
        self.settings.keymap.as_deref()
    }

    /// The base keymap in use: the selected one if its extension is
    /// enabled, otherwise none (Sorite's default).
    pub fn active_keymap(&self) -> Option<&crate::keybindings::BaseKeymap> {
        let wanted = self.settings.keymap.as_deref()?;
        self.commands.keymaps().iter().find(|k| k.id == wanted)
    }

    /// Choose the base keymap (`None` for Sorite's default) and save the
    /// settings. The user's `[keybindings]` are kept and still win.
    pub fn set_keymap(&mut self, id: Option<&str>) -> Result<(), String> {
        if let Some(id) = id
            && !self.commands.keymaps().iter().any(|k| k.id == id)
        {
            return Err(format!("no keymap `{id}` (is its extension enabled?)"));
        }
        if self.settings.keymap.as_deref() == id {
            return Ok(());
        }
        self.settings.keymap = id.map(str::to_owned);
        self.persist_settings();
        self.rebuild_keymap();
        self.mark(crate::invalidations::Invalidation::Registry {
            registry: crate::invalidations::RegistryKind::Commands,
        });
        Ok(())
    }

    /// Report `[keybindings]` entries for commands that do not exist. A
    /// frontend calls this once after registering its own commands; the
    /// keymap itself never warns about unknown ids, since a frontend
    /// command is unknown until it is registered (NF-R7).
    pub fn check_keybindings(&mut self) {
        let warnings =
            crate::keybindings::Keymap::unknown_overrides(&self.settings.keybindings, |id| {
                self.commands.get(id).is_some()
            });
        self.notices
            .extend(warnings.into_iter().map(Notice::Warning));
    }

    fn rebuild_keymap(&mut self) {
        let base = self
            .active_keymap()
            .map(|k| (k.label.as_str(), &k.bindings));
        let (keymap, warnings) = crate::keybindings::Keymap::build_layered(
            &self.settings.keybindings,
            &self.commands.contributed_defaults(),
            base,
            |id| self.commands.get(id).is_some(),
        );
        self.notices
            .extend(warnings.into_iter().map(Notice::Warning));
        self.commands.apply_keymap(&keymap);
        self.keymap = keymap;
    }

    /// Re-detect open documents' languages and stop language services that
    /// no active language uses any more. Edits are never touched.
    fn apply_language_changes(&mut self) {
        let wanted: BTreeSet<String> = self
            .languages
            .iter()
            .filter_map(|l| l.server.as_ref().map(|s| s.id.clone()))
            .collect();
        let ids: Vec<_> = self.documents.keys().copied().collect();
        let mut orphaned = BTreeSet::new();
        let mut cleared = false;
        for id in ids {
            let doc = self.documents.get(&id).expect("listed");
            let language = self.detect_language(&doc.path, Some(&doc.text)).clone();
            let doc = self.documents.get_mut(&id).expect("listed");
            let (new_id, grammar) = (language.id.clone(), language.grammar);
            let server = language.server.as_ref().map(|s| s.id.clone());
            let changed = doc.language != new_id;
            let stale_service = doc
                .service
                .as_ref()
                .is_some_and(|key| changed || server.as_deref() != Some(key.server_id.as_str()));
            if stale_service {
                let key = doc.service.take().expect("checked");
                if let Some(uri) = &doc.uri {
                    self.services.close_document(&key, uri);
                }
                doc.diagnostics.clear();
                doc.diagnostics_freshness = DiagnosticsFreshness::None;
                orphaned.insert(key);
                cleared = true;
            }
            if changed {
                doc.language = new_id;
                self.start_syntax(id, grammar);
            }
        }
        for status in self.services.statuses() {
            if !wanted.contains(&status.key.server_id) {
                orphaned.insert(status.key);
            }
        }
        if cleared {
            self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
        }
        for key in orphaned {
            if !wanted.contains(&key.server_id) {
                self.reset_semantics();
                self.clear_stored_diagnostics(&key.server_id);
                self.services.stop(&key);
            }
        }
        let ids: Vec<_> = self.documents.keys().copied().collect();
        for id in ids {
            self.attach_service(id);
        }
    }

    /// The experimental server turned on instead of `providers`' own, when
    /// there is one: at most one, the first by id.
    fn experimental_choice(
        &self,
        providers: &ide_languages::provider::LanguageProviders,
    ) -> Option<ide_languages::provider::ProviderId> {
        let current = providers.get(ProviderRole::Semantic)?;
        self.experimental_servers()
            .into_iter()
            .find(|(server, on)| *on && server.replaces == current.as_str())
            .and_then(|(server, _)| ide_languages::provider::ProviderId::parse(server.id).ok())
    }

    /// The experimental language servers compiled in, by id, and whether
    /// each is turned on.
    pub fn experimental_servers(&self) -> Vec<(ide_languages::provider::ExperimentalServer, bool)> {
        let mut servers: Vec<_> = self
            .providers
            .iter()
            .filter_map(|p| p.experimental())
            .map(|e| {
                let on = self.settings.experiments.language_servers.contains(e.id);
                (e, on)
            })
            .collect();
        servers.sort_by_key(|(e, _)| e.id);
        servers
    }

    /// Use the experimental server `id` instead of the one it replaces, or
    /// go back. The other server is shut down before this one starts: both
    /// never serve one project at once.
    pub fn set_experimental_server(&mut self, id: &str, on: bool) -> Result<(), String> {
        if !self.experimental_servers().iter().any(|(e, _)| e.id == id) {
            return Err(format!("no experimental language server `{id}`"));
        }
        let mut next = self.settings.clone();
        let changed = if on {
            next.experiments.language_servers.insert(id.to_owned())
        } else {
            next.experiments.language_servers.remove(id)
        };
        if !changed {
            return Ok(());
        }
        next.save(&self.paths.settings())
            .map_err(|e| e.to_string())?;
        self.settings = next;
        self.rebuild_contributions();
        self.mark(crate::invalidations::Invalidation::Settings {
            keys: vec!["experiments.language_servers".into()],
        });
        Ok(())
    }

    /// Whether the server that `key`'s is an alternative to (either way
    /// round) still has a process for the same project.
    fn rival_is_alive(&self, key: &ServiceKey) -> bool {
        let id_of = |provider: &str| {
            ide_languages::provider::ProviderId::parse(provider)
                .ok()
                .and_then(|id| self.providers.get(&id))
                .and_then(|p| p.semantic().ok())
                .map(|c| c.server.id)
        };
        let live = self.services.live_commands();
        self.experimental_servers().iter().any(|(e, _)| {
            let (Some(a), Some(b)) = (id_of(e.id), id_of(e.replaces)) else {
                return false;
            };
            let rival = match key.server_id.as_str() {
                id if id == a => b,
                id if id == b => a,
                _ => return false,
            };
            live.iter()
                .any(|(k, _)| k.root == key.root && k.target == key.target && k.server_id == rival)
        })
    }

    /// Settings declared by active extensions.
    pub fn contributed_settings(&self) -> &[Contributed<SettingContribution>] {
        &self.settings_contributions
    }

    /// Stop language services, waiting briefly for orderly shutdown.
    pub fn shutdown(&mut self) {
        self.agent_sessions_shutdown();
        if let Some(ai) = self.ai.as_deref_mut() {
            ai.shutdown();
        }
        self.write_run_endings();
        // What was said last is on disk before the process ends.
        if let Some(store) = &self.conversations {
            store.flush();
        }
        self.subsystems_shutdown();
        self.services.shutdown_all(Duration::from_secs(2));
        self.close_supervisors();
    }

    /// Caret position for display (one-based line and column).
    pub fn caret_display(&self, id: DocumentId) -> Option<(usize, usize)> {
        let doc = self.documents.get(&id)?;
        let TextPosition { line, column } = doc.text.char_to_position(doc.selection.head);
        Some((line + 1, column + 1))
    }

    /// Paths of open documents that are dirty, for exit confirmation.
    pub fn unsaved_paths(&self) -> Vec<PathBuf> {
        self.documents
            .values()
            .filter(|d| d.is_dirty())
            .map(|d| d.path.clone())
            .collect()
    }
}

/// Disjoint borrows of the session: a subsystem's [`Cx`] beside the
/// subsystems themselves (ADR 0054).
pub(crate) struct Parts<'a> {
    pub(crate) cx: Cx<'a>,
    pub(crate) debug: &'a mut debug::DebugState,
    pub(crate) prediction: &'a mut prediction::PredictionState,
    pub(crate) search: &'a mut search::SearchStateHolder,
    pub(crate) symbols: &'a mut symbols::SymbolState,
    pub(crate) tools: &'a mut tool_discovery::ToolDiscovery,
    pub(crate) managed: &'a mut toolchain_install::ManagedState,
    pub(crate) tasks: &'a mut tasks::TaskState,
    pub(crate) terminals: &'a mut terminals::TerminalState,
    pub(crate) vcs: &'a mut vcs::VcsState,
    pub(crate) proposals: &'a mut crate::proposals::ProposalStore,
    pub(crate) capabilities: &'a mut crate::capabilities::CapabilityState,
    pub(crate) output: &'a mut crate::output::OutputLog,
    pub(crate) run_configs: &'a mut crate::run_configs::RunConfigState,
    pub(crate) breakpoints: &'a mut crate::breakpoints::BreakpointStore,
    pub(crate) appearance: &'a mut crate::appearance::Appearance,
    pub(crate) artifacts: &'a mut crate::artifacts::ArtifactState,
    pub(crate) decorations: &'a mut crate::decorations::Decorations,
    pub(crate) test_explorer: &'a mut crate::test_explorer::TestExplorer,
    pub(crate) coverage: &'a mut crate::coverage::CoverageState,
    pub(crate) dependencies: &'a mut crate::dependencies::DependencyState,
    pub(crate) analysis: &'a mut analysis::AnalysisState,
    pub(crate) resource_monitor: &'a mut resource_monitor::ResourceMonitor,
    pub(crate) profiling: &'a mut profiling::ProfilingState,
    pub(crate) http: &'a mut http_client::HttpClientState,
    pub(crate) documentation: &'a mut documentation::DocumentationState,
    pub(crate) hosting: &'a mut hosting::HostingState,
    pub(crate) service_connections: &'a mut services::ServicesState,
    pub(crate) recent: &'a mut recent_projects::RecentProjectsState,
    pub(crate) scaffolds: &'a mut project_templates::ProjectTemplatesState,
    pub(crate) index_stores: &'a mut crate::index_store::IndexStores,
    pub(crate) indexing: &'a mut crate::indexing::Indexing,
    pub(crate) credentials: &'a mut credentials::CredentialState,
    pub(crate) agent_sessions: Option<&'a mut crate::agent_sessions::AgentSessions>,
    pub(crate) conversations: Option<&'a mut crate::conversation_store::ConversationStore>,
    pub(crate) project_model: &'a mut crate::project_model::ProjectModelState,
    #[cfg(feature = "extension-modules")]
    pub(crate) modules: &'a mut extension_modules::ModuleState,
    pub(crate) workspace_session: &'a mut crate::workspace_session::WorkspaceSession,
}

impl Ide {
    pub(crate) fn parts(&mut self, now: Instant) -> Parts<'_> {
        Parts {
            cx: Cx::new(
                now,
                crate::access::Access {
                    roots: &self.roots,
                    trust: &self.trust,
                    state: &self.access,
                    extensions: &self.extensions,
                    // A subsystem's check never sees agent sessions (the
                    // subsystem is borrowed beside it), so an agent call in
                    // a session reaching one is refused: fail closed.
                    agents: None,
                },
                &mut self.invalidations,
                &mut self.exclusions,
                &self.waker,
            ),
            debug: &mut self.debug,
            prediction: &mut self.prediction,
            search: &mut self.search,
            symbols: &mut self.symbols,
            tools: &mut self.tools,
            managed: &mut self.managed,
            tasks: &mut self.tasks,
            terminals: &mut self.terminals,
            vcs: &mut self.vcs,
            proposals: &mut self.proposals,
            capabilities: &mut self.capabilities,
            output: &mut self.output,
            run_configs: &mut self.run_configs,
            breakpoints: &mut self.breakpoints,
            appearance: &mut self.appearance,
            artifacts: &mut self.artifacts,
            decorations: &mut self.decorations,
            test_explorer: &mut self.test_explorer,
            coverage: &mut self.coverage,
            dependencies: &mut self.dependencies,
            analysis: &mut self.analysis,
            resource_monitor: &mut self.resource_monitor,
            profiling: &mut self.profiling,
            http: &mut self.http,
            documentation: &mut self.documentation,
            hosting: &mut self.hosting,
            service_connections: &mut self.service_connections,
            recent: &mut self.recent,
            scaffolds: &mut self.scaffolds,
            index_stores: &mut self.index_stores,
            indexing: &mut self.indexing,
            credentials: &mut self.credentials,
            agent_sessions: self.agent_sessions.as_mut(),
            conversations: self.conversations.as_mut(),
            project_model: &mut self.project_model,
            #[cfg(feature = "extension-modules")]
            modules: &mut self.modules,
            workspace_session: &mut self.workspace_session,
        }
    }

    /// Every subsystem, in a fixed order. The composition root iterates, so
    /// a lifecycle step cannot skip one.
    fn each_subsystem(
        &mut self,
        now: Instant,
        mut step: impl FnMut(&mut dyn Subsystem, &mut Cx<'_>),
    ) {
        let Parts {
            mut cx,
            debug,
            prediction,
            search,
            symbols,
            tools,
            managed,
            tasks,
            terminals,
            vcs,
            proposals,
            capabilities,
            output,
            run_configs,
            breakpoints,
            appearance,
            artifacts,
            decorations,
            test_explorer,
            coverage,
            dependencies,
            analysis,
            resource_monitor,
            profiling,
            http,
            documentation,
            hosting,
            service_connections,
            recent,
            scaffolds,
            index_stores,
            indexing,
            credentials,
            agent_sessions,
            conversations,
            project_model,
            workspace_session,
            #[cfg(feature = "extension-modules")]
            modules,
        } = self.parts(now);
        let all: [&mut dyn Subsystem; 34] = [
            debug,
            prediction,
            search,
            symbols,
            tools,
            managed,
            tasks,
            terminals,
            vcs,
            proposals,
            capabilities,
            output,
            run_configs,
            breakpoints,
            appearance,
            artifacts,
            decorations,
            test_explorer,
            coverage,
            dependencies,
            analysis,
            resource_monitor,
            profiling,
            http,
            documentation,
            hosting,
            service_connections,
            recent,
            scaffolds,
            index_stores,
            indexing,
            credentials,
            project_model,
            workspace_session,
        ];
        for subsystem in all {
            step(subsystem, &mut cx);
        }
        // Created on the first approved charter (AG-003).
        if let Some(agent_sessions) = agent_sessions {
            step(agent_sessions, &mut cx);
        }
        // Opened when the AI workbench is first used (AW-005).
        if let Some(conversations) = conversations {
            step(conversations, &mut cx);
        }
        #[cfg(feature = "extension-modules")]
        step(modules, &mut cx);
    }

    fn subsystems_poll(&mut self, now: Instant) {
        self.each_subsystem(now, |s, cx| s.poll(cx));
    }

    /// Trust or sharing changed: every subsystem re-checks its work.
    pub(crate) fn subsystems_permission_changed(&mut self) {
        self.each_subsystem(Instant::now(), |s, cx| s.permission_changed(cx));
        self.recheck_binary();
        self.recheck_layouts();
        self.recheck_crash();
        self.recheck_bytes();
        self.recheck_build_reports();
    }

    /// The set of open folders changed (added, removed, closed).
    pub(crate) fn subsystems_roots_changed(&mut self) {
        self.each_subsystem(Instant::now(), |s, cx| s.roots_changed(cx));
        self.bookmarks_roots_changed();
        self.recheck_binary();
        self.recheck_layouts();
        self.recheck_crash();
        self.recheck_bytes();
        self.recheck_build_reports();
        self.recheck_generated_code();
        self.recheck_code_health();
        self.recheck_documentation_checks();
        self.recheck_style_sheets();
        self.recheck_accessibility();
        self.recheck_gherkin();
        self.recheck_localization();
        self.recheck_migrations();
    }

    /// A target reconnected: every subsystem resynchronises once.
    #[cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]
    /// Supervised services of a disconnected target: language servers are
    /// suspended, a debug session on it ends (PF-011).
    pub(crate) fn supervised_target_lost(&mut self, target: &crate::targets::ExecutionTarget) {
        self.services.target_disconnected(target);
        let mut lost = false;
        for active in &mut self.debug.sessions {
            if active.session.target() == target {
                active.session.target_lost();
                lost = true;
            }
        }
        if lost {
            self.mark(crate::contracts::Invalidation::Debug);
        }
    }

    /// The target is back: suspended language servers that documents still
    /// need start again.
    pub(crate) fn supervised_target_back(&mut self, target: &crate::targets::ExecutionTarget) {
        if let Err(err) = self.services.target_reconnected(target) {
            log::warn!("a language server of a reconnected target did not start: {err}");
        }
    }

    pub(crate) fn subsystems_resync(&mut self, target: &crate::targets::ExecutionTarget) {
        self.each_subsystem(Instant::now(), |s, cx| s.resync(cx, target));
    }

    /// Jobs in flight whose work belongs to `target`.
    #[cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]
    pub(crate) fn pending_jobs_for(&self, target: &crate::targets::ExecutionTarget) -> Vec<JobId> {
        self.jobs
            .iter()
            .filter(|(_, job)| self.job_target(job).as_ref() == Some(target))
            .map(|(id, _)| *id)
            .collect()
    }

    /// The target a job's files live on (`None`: not a workspace file
    /// service, or local).
    fn job_target(&self, job: &PendingJob) -> Option<crate::targets::ExecutionTarget> {
        if !self.targets.has_remote() {
            return None;
        }
        let target = match job {
            PendingJob::Open { path, .. } | PendingJob::Save { path, .. } => self.target_of(path),
            PendingJob::Reload { doc, .. } | PendingJob::Probe { doc, .. } => {
                self.target_of(&self.documents.get(doc)?.path)
            }
            PendingJob::List { root, .. } => self.targets.target_of_root(*root),
            PendingJob::FileOp { op, .. } => match op {
                fileops::FileOp::CreateFile(p)
                | fileops::FileOp::CreateFolder(p)
                | fileops::FileOp::Delete(p) => self.target_of(p),
                fileops::FileOp::Rename { from, .. } => self.target_of(from),
            },
            _ => return None,
        };
        (target != crate::targets::ExecutionTarget::Local).then_some(target)
    }

    /// Background replies of non-local targets pass their transport: held
    /// for its latency, lost or failed by it, or interrupted by a
    /// disconnection. Local replies pass unchanged.
    fn through_targets(
        &mut self,
        mut done: Vec<(JobId, Outcome)>,
        events: &mut Vec<IdeEvent>,
    ) -> Vec<(JobId, Outcome)> {
        if !self.targets.has_remote() {
            return done;
        }
        let now = Instant::now();
        let released = self.targets.release(now);
        let mut out = Vec::with_capacity(done.len() + released.len());
        let arrivals = done
            .drain(..)
            .map(|(id, o)| (id, o, Some(now)))
            .chain(released.into_iter().map(|(id, o)| (id, o, None)));
        for (id, outcome, arrived) in arrivals {
            let Some(target) = self.jobs.get(&id).and_then(|job| self.job_target(job)) else {
                out.push((id, outcome));
                continue;
            };
            match self.targets.deliver(id, &target, outcome, arrived) {
                crate::targets::Delivery::Apply(outcome) => out.push((id, *outcome)),
                crate::targets::Delivery::Hold => {}
                crate::targets::Delivery::Fail(error) => {
                    if let Some(job) = self.jobs.remove(&id) {
                        self.job_failed(job, error, events);
                    }
                }
            }
        }
        out
    }

    /// A workspace service reply was lost or failed: say so; nothing is
    /// replayed and no unsaved text is touched.
    fn job_failed(
        &mut self,
        job: PendingJob,
        error: crate::targets::ContractError,
        events: &mut Vec<IdeEvent>,
    ) {
        match job {
            PendingJob::Save { doc, path, .. } => {
                self.resave.remove(&doc);
                events.push(IdeEvent::SaveFailed {
                    id: doc,
                    error: SaveError::Target { path, error },
                });
            }
            PendingJob::Open { path, .. } => {
                events.push(IdeEvent::Notice(Notice::Error(format!(
                    "{}: {error}",
                    path.display()
                ))));
            }
            PendingJob::List { root, job } => {
                if let Some(workspace) = self.roots.iter_mut().find(|r| r.id() == root) {
                    workspace.tree.cancel_expand(&job);
                }
                events.push(IdeEvent::Notice(Notice::Error(format!(
                    "listing a folder failed: {error}"
                ))));
            }
            PendingJob::FileOp { .. } => {
                events.push(IdeEvent::Notice(Notice::Error(format!(
                    "the file operation's result is unknown: {error}"
                ))));
            }
            PendingJob::Reload { .. } | PendingJob::Probe { .. } => {}
            _ => {}
        }
        events.push(IdeEvent::Changed);
    }

    /// No program is left half started when this process ends. Those of
    /// these supervisors that run are not stopped: one of them may be a
    /// commit or a push.
    fn close_supervisors(&self) {
        self.services.supervisor().close();
        self.vcs_supervisor().close();
        self.requirement_supervisor().close();
        self.probe_supervisor().close();
        self.recent.supervisor.close();
        self.scaffolds.supervisor.close();
    }

    fn subsystems_shutdown(&mut self) {
        self.each_subsystem(Instant::now(), |s, _| s.shutdown());
    }
}

impl Drop for Ide {
    fn drop(&mut self) {
        self.icon_images.close();
        self.credentials.settle(Duration::from_secs(1));
        self.debug.shutdown();
        self.prediction.shutdown();
        self.shutdown_tasks(Duration::from_millis(500));
        self.services.shutdown_all(Duration::from_millis(500));
        self.close_supervisors();
    }
}

/// The language provider role a capability contract stands for.
fn role_of_contract(contract: &str) -> Option<ProviderRole> {
    let (label, _) = ide_extensions::contracts::LANGUAGE_ROLE_CONTRACTS
        .iter()
        .find(|(_, c)| *c == contract)?;
    ProviderRole::ALL
        .into_iter()
        .find(|role| role.label() == *label)
}

/// Which providers the languages use, to notice when discovery is stale.
fn provider_set(languages: &LanguageRegistry) -> Vec<LanguageProviders> {
    languages.iter().map(|l| l.providers.clone()).collect()
}

fn acknowledged(version: Option<ExternalVersion>) -> Option<Fingerprint> {
    match version {
        Some(ExternalVersion::Present(fingerprint)) => Some(fingerprint),
        _ => None,
    }
}

fn to_utf16(position: ide_languages::lsp::lsp_types::Position) -> Utf16Position {
    Utf16Position {
        line: position.line,
        character: position.character,
    }
}

/// A diagnostic code as text (servers send numbers or strings).
pub(crate) fn code_text(code: &ide_languages::lsp::lsp_types::NumberOrString) -> String {
    match code {
        ide_languages::lsp::lsp_types::NumberOrString::Number(n) => n.to_string(),
        ide_languages::lsp::lsp_types::NumberOrString::String(s) => s.clone(),
    }
}

/// Highlights of a line-oriented supporting format (ignore files, Git
/// config and attributes, EditorConfig, Yarn and Gradle lockfiles): each
/// line is classified on its own, so only the asked lines are read.
fn line_format_spans(
    doc: &crate::documents::OpenDocument,
    lines: Range<usize>,
) -> Vec<(Range<usize>, HighlightClass)> {
    use ide_languages::structured::{Format, lines::highlight_line};
    let Some(Format::Lines(format)) = doc.structured.as_ref().map(|s| s.format) else {
        return Vec::new();
    };
    let text = &doc.text;
    let mut out = Vec::new();
    for line in lines.start..lines.end.min(text.len_lines()) {
        let Some(content) = text.line(line) else {
            continue;
        };
        let content = content.to_string();
        // Very long lines are left plain.
        if content.len() > 64 * 1024 {
            continue;
        }
        let start = text.line_to_char(line);
        let chars = ide_languages::structured::CharIndex::new(&content);
        for (range, class) in highlight_line(format, content.trim_end_matches(['\n', '\r'])) {
            out.push((
                start + chars.char(range.start)..start + chars.char(range.end),
                class,
            ));
        }
    }
    out
}

/// The line decoration providers compiled into this build.
fn default_line_providers() -> Vec<std::sync::Arc<dyn ide_contracts::decorations::LineProvider>> {
    #[cfg(feature = "editor-decorations")]
    {
        ide_editor_decorations::line_providers()
    }
    #[cfg(not(feature = "editor-decorations"))]
    {
        Vec::new()
    }
}

/// The computed decoration providers compiled into this build.
fn default_decoration_providers()
-> Vec<std::sync::Arc<dyn ide_contracts::decorations::ScanProvider>> {
    #[cfg(feature = "editor-decorations")]
    {
        ide_editor_decorations::providers()
    }
    #[cfg(not(feature = "editor-decorations"))]
    {
        Vec::new()
    }
}
