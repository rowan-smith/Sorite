//! The Python ecosystem (ADR 0042): projects and packages, interpreter
//! selection, interpreter tasks, Pyright settings, the debugpy launch plan
//! and prediction.
//!
//! Everything here implements `ide-language-api`; the registry in
//! `ide-languages` composes it when its `python` feature is on.

use std::sync::Arc;

use ide_language_api::prelude::{LanguageProvider, ServerConfig};

pub mod bytecode;
pub mod config_keys;
mod dependencies;
mod environments;
pub mod frameworks;
mod inspections;
pub mod literals;
mod packages;
mod predict;
mod profiling;
mod project_facts;
mod providers;
mod refactorings;
mod requirements;
mod steps;
mod tasks_query;
pub mod templates;
mod testing;
mod unused_deps;

pub use requirements::pep440;
pub use requirements::{REQUIREMENT_FILES, read_manifests, read_version_files};

/// Listing providers: bytecode from the selected interpreter (Phase 3
/// 025).
pub fn listing_providers() -> Vec<Arc<dyn ide_artifacts::ListingProvider>> {
    vec![Arc::new(bytecode::BytecodeListings::new())]
}

/// Where Python interpreters, Pyright and debugpy live (data for the
/// shared toolchain service).
pub const PROBES: &str = include_str!("probes.toml");

/// Pyright's language server (MIT), installed by the user with npm or
/// pip; it needs Node.js.
pub fn pyright() -> ServerConfig {
    ServerConfig::new("pyright", "pyright-langserver", &["--stdio"])
        .needing(&["node"])
        .inheriting(&["VIRTUAL_ENV", "CONDA_PREFIX"])
        // Pyright 1.1.414 finds references and renames by checking every
        // source file on demand, but a request that arrives before it has
        // listed the workspace (after `workspace/configuration`) is
        // answered from an empty program. It says it has listed it only in
        // the log line "Found N source files" (P4-034 checkpoint; contract
        // 3.30).
        .ready_when(ide_language_api::ServerReadiness::Message {
            method: "window/logMessage".into(),
            pointer: "/message".into(),
            patterns: vec![
                "Found * source file*".into(),
                "No source files found*".into(),
            ],
        })
}

/// The Python providers.
pub fn providers() -> Vec<Arc<dyn LanguageProvider>> {
    vec![
        Arc::new(providers::PythonProjects::new()),
        Arc::new(providers::PythonToolchain::new()),
        Arc::new(providers::PyrightSemantic::new()),
        Arc::new(providers::PythonTasks::new()),
        Arc::new(providers::PythonDebug::new()),
        Arc::new(predict::PythonPrediction::new()),
        Arc::new(dependencies::PythonDependencies::new()),
        Arc::new(ide_language_api::embedded::LiteralsProvider::new(
            "sorite.python/literals",
            Arc::new(literals::PythonLiterals),
        )),
    ]
}

/// Largest manifest file read to name a target.
const MAX_MANIFEST_READ: u64 = 256 * 1024;

/// A small TOML file (a manifest), parsed; `None` when absent, too large
/// or malformed.
fn read_small_toml(path: &std::path::Path) -> Option<toml::Table> {
    ide_language_api::support::read_small_file(path, MAX_MANIFEST_READ)?
        .parse()
        .ok()
}
