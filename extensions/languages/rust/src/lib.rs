//! The Rust ecosystem (ADR 0042): Cargo projects, the Rust toolchain,
//! Cargo tasks, the debug launch plan, prediction and rust-analyzer.
//!
//! Everything here implements `ide-language-api`; the registry in
//! `ide-languages` composes it when its `rust` feature is on.

use std::sync::Arc;

use ide_language_api::prelude::{LanguageProvider, ServerConfig};
use ide_language_api::support::ServerProvider;

mod dependencies;
mod inspections;
pub mod literals;
mod packages;
mod predict;
mod profiling;
mod project_facts;
mod providers;
mod refactorings;
pub mod relations;
mod requirements;
pub mod templates;
mod testing;
mod unused_deps;

pub use requirements::{REQUIREMENT_FILES, read_version_files};

/// Where Rust toolchains, rust-analyzer and native debug adapters live
/// (data for the shared toolchain service).
pub const PROBES: &str = include_str!("probes.toml");

/// rust-analyzer, found by the host on the toolchain's `PATH`.
pub fn rust_analyzer() -> ServerConfig {
    ServerConfig::new("rust-analyzer", "rust-analyzer", &[])
        .inheriting(&["CARGO_", "RUSTUP_", "RUST"])
}

/// The Rust providers.
pub fn providers() -> Vec<Arc<dyn LanguageProvider>> {
    vec![
        Arc::new(providers::CargoProjects::new()),
        Arc::new(providers::RustToolchain::new()),
        Arc::new(providers::CargoTasks::new()),
        Arc::new(providers::RustDebug::new()),
        Arc::new(dependencies::CargoDependencies::new()),
        Arc::new(predict::RustPrediction::new()),
        Arc::new(
            ServerProvider::new("sorite.rust/rust-analyzer", rust_analyzer())
                .with_lens_commands(&["rust-analyzer.showReferences"])
                .with_refactorings(refactorings::TABLE)
                .with_inspections(inspections::FAMILIES)
                .with_unused_code(&inspections::UNUSED),
        ),
        Arc::new(ide_language_api::embedded::LiteralsProvider::new(
            "sorite.rust/literals",
            Arc::new(literals::RustLiterals),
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

#[cfg(test)]
mod tests {
    #[test]
    fn rust_analyzer_inherits_the_cargo_and_rustup_variables_only() {
        let server = super::rust_analyzer();
        assert_eq!(server.inherit_env, ["CARGO_", "RUSTUP_", "RUST"]);
        assert!(super::providers().iter().any(|p| {
            p.client_lens_commands()
                .contains(&"rust-analyzer.showReferences")
        }));
    }
}
