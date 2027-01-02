//! The Java ecosystem (ADR 0042): Maven, Gradle and standalone projects,
//! JDK selection, build, run and test tasks with JUnit results, Eclipse
//! JDT Language Server settings and JVM launch and attach plans.
//!
//! Everything here implements `ide-language-api`; the registry in
//! `ide-languages` composes it when its `java` feature is on. Discovery
//! reads build files and sources as text: Maven and Gradle never run to
//! discover anything. The Tree-sitter grammar lives in `ide-languages`,
//! because the syntax service highlights Java before any provider is
//! active.

use std::sync::Arc;

use ide_language_api::prelude::{LanguageProvider, ServerConfig};

pub mod bytecode;
pub mod config_keys;
pub mod debug;
mod dependencies;
pub mod frameworks;
mod inspections;
pub mod jvm;
pub mod literals;
mod model;
mod packages;
mod predict;
mod profiling;
mod project_facts;
mod providers;
mod refactorings;
pub mod relations;
mod requirements;
mod steps;
mod tasks;
mod testing;
mod unused_deps;

pub use requirements::{REQUIREMENT_FILES, read_manifests, read_version_files};

/// Where JDKs, Maven, Gradle and JDT LS live (data for the shared
/// toolchain service).
pub const PROBES: &str = include_str!("probes.toml");

/// Eclipse JDT Language Server (EPL-2.0), installed by the user. Its
/// launcher is a Python 3 script that starts a JVM: 1.64 needs Java 25
/// (its OSGi bundles require JavaSE 25; earlier releases ran on 21). That
/// JDK is an IDE-side service requirement, resolved apart from every
/// project's JDK, so the project keeps its own JDK and language level;
/// without a Java 25 the server gets the launch `PATH` and reports what
/// it lacks. Its index lives in a folder private to the server and
/// workspace folder.
///
/// When the java-debug plugin is installed, the server loads it as a
/// bundle so Java programs can be debugged ([`debug`]).
pub fn jdtls() -> ServerConfig {
    let mut config = ServerConfig::new("jdtls", "jdtls", &["-data", "{data}"])
        .inheriting(&["MAVEN_", "GRADLE_", "JAVA_TOOL_OPTIONS"])
        .needing(&["java>=25"])
        // JDT LS imports projects after `initialize` and reports
        // `language/status` `ServiceReady` when done (contract 3.29).
        .ready_when(ide_language_api::ServerReadiness::Status {
            method: "language/status".into(),
            pointer: "/type".into(),
            ready: vec![serde_json::Value::from("ServiceReady")],
            busy: vec![serde_json::Value::from("Starting")],
            capability: None,
        });
    if let Some(plugin) = debug::find_plugin() {
        config.initialization_options = Some(serde_json::json!({ "bundles": [plugin] }));
    }
    config
}

/// The Java providers.
/// The Java artifact inspectors (Phase 3 023), registered by the core
/// under the Java module.
pub fn artifact_providers() -> Vec<Arc<dyn ide_artifacts::ArtifactProvider>> {
    vec![Arc::new(bytecode::ClassProvider::new())]
}

pub fn providers() -> Vec<Arc<dyn LanguageProvider>> {
    vec![
        Arc::new(providers::JavaProjects::new()),
        Arc::new(providers::JavaToolchain::new()),
        Arc::new(providers::JdtlsSemantic::new()),
        Arc::new(tasks::JavaTasks::new()),
        Arc::new(debug::JavaDebug::new()),
        Arc::new(predict::JavaPrediction::new()),
        Arc::new(dependencies::JvmDependencies::new()),
        Arc::new(ide_language_api::embedded::LiteralsProvider::new(
            "sorite.java/literals",
            Arc::new(literals::JavaLiterals),
        )),
    ]
}

/// Largest build file or source file read.
const MAX_FILE_READ: u64 = 256 * 1024;

fn read_small(path: &std::path::Path) -> Option<String> {
    ide_language_api::support::read_small_file(path, MAX_FILE_READ)
}

#[cfg(test)]
mod tests {
    #[test]
    fn jdtls_needs_java_25_and_keeps_its_index_outside_the_workspace() {
        let server = super::jdtls();
        assert_eq!(server.runtimes, ["java>=25"]);
        assert_eq!(server.args, ["-data", "{data}"]);
        assert!(!server.inherit_env.iter().any(|p| p == "JAVA_HOME"));
    }

    #[test]
    fn the_probes_parse() {
        let probes = ide_toolchains::Probes::parse(super::PROBES).unwrap();
        assert_eq!(probes.ecosystem(), "java");
    }
}
