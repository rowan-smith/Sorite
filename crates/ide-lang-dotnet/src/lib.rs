//! The .NET ecosystem (ADR 0042): solutions and C# projects, SDK
//! selection, `dotnet` tasks, the debug launch plan, C# prediction and
//! csharp-ls.
//!
//! Everything here implements `ide-language-api`; the registry in
//! `ide-languages` composes it when its `dotnet` feature is on.

use std::sync::Arc;

use ide_language_api::prelude::{LanguageProvider, ServerConfig};
use ide_language_api::support::ServerProvider;

mod predict;
mod providers;
mod requirements;

pub use requirements::{REQUIREMENT_FILES, read_version_files};

/// Where .NET SDKs, csharp-ls and netcoredbg live (data for the shared
/// toolchain service).
pub const PROBES: &str = include_str!("probes.toml");

/// csharp-ls (MIT), a Roslyn-based C# server the user installs with
/// `dotnet tool install --global csharp-ls`.
pub fn csharp_ls() -> ServerConfig {
    ServerConfig::new("csharp-ls", "csharp-ls", &[])
}

/// The .NET providers.
pub fn providers() -> Vec<Arc<dyn LanguageProvider>> {
    vec![
        Arc::new(providers::DotnetProjects::new()),
        Arc::new(providers::DotnetToolchain::new()),
        Arc::new(providers::DotnetTasks::new()),
        Arc::new(providers::DotnetDebug::new()),
        Arc::new(predict::CSharpPrediction::new()),
        Arc::new(ServerProvider::new("axiom.csharp/csharp-ls", csharp_ls())),
    ]
}
