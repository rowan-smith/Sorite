//! The .NET ecosystem (ADR 0042): solutions and C# projects, SDK
//! selection, `dotnet` tasks, the debug launch plan, C# prediction and
//! csharp-ls.
//!
//! Everything here implements `ide-language-api`; the registry in
//! `ide-languages` composes it when its `dotnet` feature is on.

use std::sync::Arc;

use ide_language_api::prelude::{LanguageProvider, ServerConfig, ServerReadiness};
use ide_language_api::support::ServerProvider;

pub mod assembly;
pub mod config_keys;
mod dependencies;
pub mod frameworks;
mod inspections;
mod launch_settings;
pub mod literals;
mod migrations;
mod msbuild_files;
mod packages;
mod predict;
mod profiling;
mod project_facts;
mod providers;
pub mod queries;
mod refactorings;
pub mod relations;
mod requirements;
pub mod roslyn;
mod steps;
pub mod templates;
mod testing;

pub use requirements::{REQUIREMENT_FILES, read_project_files, read_version_files};

/// Where .NET SDKs, csharp-ls and netcoredbg live (data for the shared
/// toolchain service).
pub const PROBES: &str = include_str!("probes.toml");

/// csharp-ls (MIT), a Roslyn-based C# server the user installs with
/// `dotnet tool install --global csharp-ls`.
pub fn csharp_ls() -> ServerConfig {
    ServerConfig::new("csharp-ls", "csharp-ls", &[])
        .inheriting(&["DOTNET_", "NUGET_"])
        .needing(&["dotnet-runtime"])
        .ready_when(ServerReadiness::Progress {
            // csharp-ls 0.28 reports loading each workspace folder as one
            // work-done progress after `initialized`, and answers from an
            // empty workspace before it begins (contract 3.29).
            titles: vec!["Loading workspace folder".into()],
            first: true,
            project: None,
        })
}

/// csharp-ls reads each project for one target framework, on every system
/// (P4E-072, version 0.28): a use that only another one compiles is in none
/// of its answers, and a rename leaves it as it is.
fn one_framework(project: &ide_language_api::provider::ProjectDescriptor) -> Option<String> {
    let several: Vec<_> = project
        .targets
        .iter()
        .filter(|t| t.frameworks.len() > 1)
        .collect();
    let first = several.first()?;
    let others = match several.len() - 1 {
        0 => String::new(),
        1 => " and one more project".to_owned(),
        n => format!(" and {n} more projects"),
    };
    Some(format!(
        "csharp-ls reads a project for one target framework only, and {} ({}){others} is built for \
         several: uses in `#if` code of the others are missing",
        first.name,
        first.frameworks.join(", "),
    ))
}

/// The .NET artifact inspectors (Phase 3 022), registered by the core
/// under the C# module.
pub fn artifact_providers() -> Vec<Arc<dyn ide_artifacts::ArtifactProvider>> {
    vec![Arc::new(assembly::AssemblyProvider::new())]
}

/// The .NET providers.
pub fn providers() -> Vec<Arc<dyn LanguageProvider>> {
    vec![
        Arc::new(providers::DotnetProjects::new()),
        Arc::new(providers::DotnetToolchain::new()),
        Arc::new(providers::DotnetTasks::new()),
        Arc::new(providers::DotnetDebug::new()),
        Arc::new(predict::CSharpPrediction::new()),
        Arc::new(dependencies::NuGetDependencies::new()),
        Arc::new(ide_language_api::embedded::LiteralsProvider::new(
            "sorite.csharp/literals",
            Arc::new(literals::CSharpLiterals),
        )),
        Arc::new(
            ServerProvider::new("sorite.csharp/csharp-ls", csharp_ls())
                .with_left_out(one_framework)
                .with_refactorings(refactorings::TABLE)
                .with_inspections(inspections::FAMILIES)
                .with_unused_code(&inspections::UNUSED),
        ),
        Arc::new(
            ServerProvider::new(roslyn::EXPERIMENT.id, roslyn::server())
                .with_refactorings(roslyn::TABLE)
                .with_action_groups(&roslyn::ACTION_GROUPS)
                .with_inspections(inspections::FAMILIES)
                .with_unused_code(&inspections::UNUSED)
                .with_open_project(roslyn::open_project)
                .with_selection(roslyn::apply_selection)
                .experimental(roslyn::EXPERIMENT),
        ),
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn csharp_ls_inherits_the_dotnet_and_nuget_variables_only() {
        assert_eq!(super::csharp_ls().inherit_env, ["DOTNET_", "NUGET_"]);
    }

    /// Only a project built for several frameworks has uses to leave out.
    #[test]
    fn what_csharp_ls_leaves_out_names_the_project_and_its_frameworks() {
        use ide_language_api::provider::{ProjectDescriptor, ProjectTarget};
        let target = |name: &str, frameworks: &[&str]| ProjectTarget {
            name: name.into(),
            frameworks: frameworks.iter().map(|f| (*f).to_owned()).collect(),
            ..Default::default()
        };
        let project = |targets: Vec<ProjectTarget>| ProjectDescriptor {
            id: "p".into(),
            provider: ide_language_api::provider::ProviderId::parse("sorite.csharp/project")
                .unwrap(),
            root: "/work".into(),
            language: ide_language_api::LanguageId::new("csharp"),
            targets,
            toolchain: None,
            model: Default::default(),
        };
        let app = target("App", &["net10.0"]);
        assert_eq!(super::one_framework(&project(vec![app.clone()])), None);
        let lib = target("Lib", &["net10.0", "netstandard2.0"]);
        let said = super::one_framework(&project(vec![app, lib.clone(), lib])).unwrap();
        assert!(
            said.contains("Lib (net10.0, netstandard2.0) and one more project"),
            "{said}"
        );
    }
}
