//! Language Server Protocol integration.
//!
//! [`client`] owns one server process and its JSON-RPC transport.
//! [`manager`] decides *when* servers run: lazily, shared per workspace and
//! server, released after an idle grace period, restarted after crashes.

mod client;
mod contexts;
pub mod extension;
pub mod inbox;
mod manager;
pub mod readiness;
pub mod save_check;
pub mod semantic;
mod start_watch;
mod uri;

pub use client::{
    ClientError, LspClient, PendingKind, RefreshKind, TransportEvent, TransportLimits,
};
pub use inbox::{InboundBudget, Terminal};
pub use manager::{
    LanguageServiceManager, LogLevel, ManagerEvent, ResourcePolicy, ServiceError, ServiceKey,
    ServiceState, ServiceStatus, ServiceUse,
};
pub use start_watch::CpuProbe;
pub use uri::{normalize_uri, path_to_uri, uri_to_path};

pub use ide_process::ExecutionTarget;
pub use lsp_types;

/// How to launch a language server; defined in `ide-language-api`.
pub use ide_language_api::{
    DocumentContexts, ProjectOf, SaveCheck, ServerConfig, ServerExtension, ServerReadiness,
    ServerStartup,
};
pub use readiness::{Readiness, SemanticReadiness};
pub use save_check::CheckState;
