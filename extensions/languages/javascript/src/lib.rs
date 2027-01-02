//! The JavaScript and TypeScript ecosystem (ADR 0042): npm, pnpm and Yarn
//! workspaces and lone packages, Node.js selection, script, install,
//! TypeScript, Vitest and Jest tasks with structured results, the
//! TypeScript language server, source maps, Node and browser debug
//! launch plans, and Node debugging through js-debug.
//!
//! Everything here implements `ide-language-api`; the registry in
//! `ide-languages` composes it when its `javascript` feature is on.
//! Discovery reads `package.json`, workspace and `tsconfig` files as
//! text: no package manager or compiler runs to discover anything. The
//! Tree-sitter grammars live in `ide-languages`, because the syntax
//! service highlights JavaScript and TypeScript before any provider is
//! active (Markdown fences and HTML injections use them too).

use std::sync::Arc;

use ide_language_api::prelude::{LanguageProvider, ServerConfig};

pub mod debug;
mod dependencies;
pub mod frameworks;
pub mod generated;
mod inspections;
pub mod literals;
mod markup;
mod model;
mod packages;
mod predict;
mod profiling;
mod project_facts;
mod providers;
mod refactorings;
pub mod relations;
mod requirements;
pub mod sourcemap;
mod steps;
mod tasks;
pub mod templates;
mod testing;
mod unused_deps;

pub use requirements::{REQUIREMENT_FILES, read_manifests, read_version_files, semver_range};

/// Where Node.js, npm, pnpm, Yarn and the TypeScript language server live
/// (data for the shared toolchain service).
pub const PROBES: &str = include_str!("probes.toml");

/// typescript-language-server (Apache-2.0), installed by the user with a
/// package manager; a Node program, so Node.js is an IDE-side service
/// requirement resolved apart from every project's Node. For semantics it
/// uses the project's own TypeScript (`node_modules/typescript` of the
/// workspace folder) when installed, else the TypeScript it was installed
/// with; the project's package target shows which.
pub fn typescript_language_server() -> ServerConfig {
    ServerConfig::new(
        "typescript-language-server",
        "typescript-language-server",
        &["--stdio"],
    )
    .inheriting(&["NODE_OPTIONS", "TSS_"])
    .needing(&["node"])
    // typescript-language-server 6.1 answers references from the open
    // file alone until tsserver has loaded the project, which it reports
    // as the work-done progress "Initializing JS/TS language features".
    // A file outside any tsconfig project gets no such run and no
    // project-wide answers (P4-034 checkpoint; contract 3.29).
    .ready_when(ide_language_api::ServerReadiness::Progress {
        titles: vec!["Initializing JS/TS language features".into()],
        first: true,
        project: None,
    })
}

/// Artifact inspectors: generated JavaScript with its source map (Phase 3
/// 025).
pub fn artifact_providers() -> Vec<Arc<dyn ide_artifacts::ArtifactProvider>> {
    vec![Arc::new(generated::GeneratedProvider::new())]
}

/// The JavaScript and TypeScript providers.
pub fn providers() -> Vec<Arc<dyn LanguageProvider>> {
    vec![
        Arc::new(providers::JsProjects::new()),
        Arc::new(providers::NodeToolchain::new()),
        Arc::new(providers::TsSemantic::new()),
        Arc::new(tasks::JsTasks::new()),
        Arc::new(debug::NodeDebug::new()),
        Arc::new(predict::JsPrediction::new()),
        Arc::new(dependencies::NodeDependencies::new()),
        Arc::new(ide_language_api::embedded::LiteralsProvider::new(
            "sorite.javascript/literals",
            Arc::new(literals::JsLiterals),
        )),
    ]
}

/// Largest manifest or configuration file read.
const MAX_FILE_READ: u64 = 1024 * 1024;

fn read_small(path: &std::path::Path) -> Option<String> {
    ide_language_api::support::read_small_file(path, MAX_FILE_READ)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_server_needs_node_and_speaks_stdio() {
        let server = super::typescript_language_server();
        assert_eq!(server.runtimes, ["node"]);
        assert_eq!(server.args, ["--stdio"]);
    }

    #[test]
    fn the_probes_parse() {
        let probes = ide_toolchains::Probes::parse(super::PROBES).unwrap();
        assert_eq!(probes.ecosystem(), "javascript");
    }
}
