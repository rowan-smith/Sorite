//! The Rust ecosystem (ADR 0042): Cargo projects, the Rust toolchain,
//! Cargo tasks, the debug launch plan, prediction and rust-analyzer.
//!
//! Everything here implements `ide-language-api`; the registry in
//! `ide-languages` composes it when its `rust` feature is on.

use std::sync::Arc;

use ide_language_api::prelude::{LanguageProvider, ServerConfig};
use ide_language_api::support::ServerProvider;

mod agent_build;
mod build_results;
mod cargo_programs;
mod dependencies;
pub mod frameworks;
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
mod script_sources;
pub mod templates;
mod testing;
mod unused_deps;
mod vendored;

pub use requirements::{REQUIREMENT_FILES, read_version_files};

/// Where Rust toolchains, rust-analyzer and native debug adapters live
/// (data for the shared toolchain service).
pub const PROBES: &str = include_str!("probes.toml");

/// rust-analyzer, found by the host on the toolchain's `PATH`.
pub fn rust_analyzer() -> ServerConfig {
    ServerConfig::new("rust-analyzer", "rust-analyzer", &[])
        .inheriting(&["CARGO_", "RUSTUP_", "RUST"])
        .ready_when(readiness())
        // Name and type errors come from `cargo check`, started by a save
        // and once after loading (seen with 1.97: one token per workspace,
        // its problems published before the progress ends).
        .checking_saves("cargo check", "rust-analyzer/flycheck/")
}

/// rust-analyzer answers while it is still loading and indexing, from the
/// files read so far (a rename found 1 of 3 uses at the P4-027
/// checkpoint). It says when it is quiescent, to clients that ask, with
/// `experimental/serverStatus` (`quiescent: true` once loading, indexing
/// and cache priming are done; flycheck is not counted). Contract 3.29.
pub fn readiness() -> ide_language_api::ServerReadiness {
    ide_language_api::ServerReadiness::Status {
        method: "experimental/serverStatus".into(),
        pointer: "/quiescent".into(),
        ready: vec![serde_json::Value::Bool(true)],
        busy: vec![serde_json::Value::Bool(false)],
        capability: Some("serverStatusNotification".into()),
    }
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
                .with_unused_code(&inspections::UNUSED)
                .with_open_project(use_toolchain)
                .with_selection(apply_selection)
                .with_less_ahead(less_ahead),
        ),
        Arc::new(ide_language_api::embedded::LiteralsProvider::new(
            "sorite.rust/literals",
            Arc::new(literals::RustLiterals),
        )),
    ]
}

/// rust-analyzer runs the compiler and Cargo of the toolchain chosen for the
/// project: it reads both from its environment before it looks on `PATH`,
/// and takes the standard library's sources from that compiler. Without a
/// choice rustup decides, as in a terminal.
pub fn use_toolchain(
    project: &ide_language_api::provider::ProjectDescriptor,
    server: &mut ServerConfig,
) {
    let Some(rustc) = &project.toolchain else {
        return;
    };
    let cargo = rustc.with_file_name(format!("cargo{}", std::env::consts::EXE_SUFFIX));
    server.env.retain(|(n, _)| n != "RUSTC" && n != "CARGO");
    for (name, tool) in [("RUSTC", rustc), ("CARGO", &cargo)] {
        if tool.is_file() {
            server
                .env
                .push((name.to_owned(), tool.to_string_lossy().into_owned()));
        }
    }
}

/// rust-analyzer follows a selected feature variant (`project.variant =
/// shop: feature fast`, from an evaluated Cargo model): the feature is
/// enabled on top of the defaults through `cargo.features`, given both as
/// initialization options and as `workspace/configuration` answers, so
/// `cfg(feature = …)` code is active or inactive as Cargo would compile
/// it. Build profiles (`project.configuration`) do not change what
/// rust-analyzer analyses, so they are not applied.
pub fn apply_selection(
    _project: &ide_language_api::provider::ProjectDescriptor,
    selected: &[(String, String)],
    server: &mut ServerConfig,
) -> Vec<String> {
    let Some((_, variant)) = selected.iter().find(|(k, _)| k == "project.variant") else {
        return Vec::new();
    };
    // `name: default features` or `name: feature X` (project_facts).
    let Some((_, rest)) = variant.split_once(": ") else {
        return Vec::new();
    };
    let features: Vec<String> = match rest {
        "default features" => Vec::new(),
        other => match other.strip_prefix("feature ") {
            Some(feature) => vec![feature.to_owned()],
            None => return Vec::new(),
        },
    };
    let cargo = serde_json::json!({ "cargo": { "features": features } });
    merge(&mut server.initialization_options, cargo.clone());
    merge(
        &mut server.settings,
        serde_json::json!({ "rust-analyzer": cargo }),
    );
    vec!["project.variant".to_owned()]
}

/// rust-analyzer without `cachePriming`: it does not work out the names of
/// every crate before the first question. Measured on Sorite's own code
/// (P4H-010): half the memory and less than half the processor time once it
/// is ready, the same answers, and a first Find References that takes 13 s
/// where it took 3 s.
fn less_ahead(server: &mut ServerConfig) {
    let off = serde_json::json!({ "cachePriming": { "enable": false } });
    merge(&mut server.initialization_options, off.clone());
    merge(
        &mut server.settings,
        serde_json::json!({ "rust-analyzer": off }),
    );
}

/// Merge `extra` into `into` (objects key by key).
fn merge(into: &mut Option<serde_json::Value>, extra: serde_json::Value) {
    fn deep(a: &mut serde_json::Value, b: serde_json::Value) {
        match (a, b) {
            (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
                for (k, v) in b {
                    deep(a.entry(k).or_insert(serde_json::Value::Null), v);
                }
            }
            (a, b) => *a = b,
        }
    }
    match into {
        Some(value) => deep(value, extra),
        None => *into = Some(extra),
    }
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
    fn loading_less_ahead_keeps_the_other_options() {
        let mut server = super::rust_analyzer();
        server.initialization_options = Some(serde_json::json!({ "cargo": { "features": ["a"] } }));
        super::less_ahead(&mut server);
        assert_eq!(
            server.initialization_options.unwrap(),
            serde_json::json!({ "cargo": { "features": ["a"] }, "cachePriming": { "enable": false } })
        );
        assert_eq!(
            server.settings.unwrap()["rust-analyzer"]["cachePriming"]["enable"],
            false
        );
    }

    #[test]
    fn rust_analyzer_inherits_the_cargo_and_rustup_variables_only() {
        let server = super::rust_analyzer();
        assert_eq!(server.inherit_env, ["CARGO_", "RUSTUP_", "RUST"]);
        assert!(super::providers().iter().any(|p| {
            p.client_lens_commands()
                .contains(&"rust-analyzer.showReferences")
        }));
    }

    #[test]
    fn the_selected_feature_variant_reaches_rust_analyzer() {
        let project = ide_language_api::provider::ProjectDescriptor {
            id: "cargo#.".into(),
            provider: ide_language_api::provider::ProviderId::parse("sorite.rust/project").unwrap(),
            root: "/w".into(),
            language: ide_language_api::LanguageId::new("rust"),
            targets: Vec::new(),
            toolchain: None,
            model: Default::default(),
        };
        let mut server = super::rust_analyzer();
        let pick = |v: &str| vec![("project.variant".to_owned(), v.to_owned())];
        let honoured = super::apply_selection(&project, &pick("app: feature fast"), &mut server);
        assert_eq!(honoured, ["project.variant"]);
        let options = server.initialization_options.clone().unwrap();
        assert_eq!(options["cargo"]["features"], serde_json::json!(["fast"]));
        let settings = server.settings.clone().unwrap();
        assert_eq!(
            settings["rust-analyzer"]["cargo"]["features"],
            serde_json::json!(["fast"])
        );
        // Default features: no extra feature, still honoured.
        super::apply_selection(&project, &pick("app: default features"), &mut server);
        assert_eq!(
            server.initialization_options.unwrap()["cargo"]["features"],
            serde_json::json!([])
        );
        // Anything else is not understood, so not claimed as honoured.
        let mut other = super::rust_analyzer();
        assert!(super::apply_selection(&project, &pick("net8.0"), &mut other).is_empty());
        let configuration = vec![("project.configuration".to_owned(), "Debug".to_owned())];
        assert!(super::apply_selection(&project, &configuration, &mut other).is_empty());
        assert_eq!(other, super::rust_analyzer());
    }
}
