//! Microsoft's Roslyn language server (`roslyn-language-server`, MIT), the
//! server behind the C# extension for VS Code, as an experimental
//! alternative to csharp-ls (ADR 0108, stage 1). It starts unmodified
//! (`--extension` is never passed). Sorite's read-only extension
//! (`roslyn/`, stage 2) is loaded into it only when the LINQ Inspector
//! first asks, and only in the exact versions named here.
//!
//! How it differs from csharp-ls, and what that means here:
//!
//! - It loads nothing by itself, so it is told which solution or projects
//!   to open, and it counts as starting until it says they are loaded.
//!   A document opened earlier would get a throwaway project in the
//!   temporary folder, with a `dotnet restore` of its own.
//! - It reports diagnostics only when asked (the client pulls them).
//! - It sends telemetry unless told not to.

use std::path::Path;

use ide_language_api::prelude::{
    ExperimentalServer, ProjectDescriptor, ServerConfig, ServerExtension, ServerStartup, TargetKind,
};
use ide_language_api::refactoring::{
    Mechanism, NO_SAFE_DELETE, RefactorEntry as E, RefactorOp as O, Support as S,
};
use ide_language_api::uri::file_uri;
use serde_json::json;

/// The server's id, and the name of its program.
pub const ID: &str = "roslyn-language-server";

pub const EXPERIMENT: ExperimentalServer = ExperimentalServer {
    id: "sorite.csharp/roslyn",
    replaces: "sorite.csharp/csharp-ls",
    title: "Roslyn language server for C#",
    description: "Experimental. Uses Microsoft's Roslyn language server instead of csharp-ls for C# files. Install it with `dotnet tool install --global roslyn-language-server --prerelease`; Sorite never downloads it.",
};

/// The version of `roslyn/src/Sorite.Roslyn.csproj`.
pub const EXTENSION_VERSION: &str = "1.0.0";
/// `Contract.Version` in `roslyn/src/Contract.cs`.
pub const EXTENSION_CONTRACT: u32 = 1;
/// The server versions the extension was tested with. Its interfaces are
/// marked experimental by Roslyn, so no other version is assumed to work.
pub const EXTENSION_SERVERS: &[&str] = &["5.13.0-1.26514.10"];

fn extension() -> ServerExtension {
    ServerExtension {
        id: "sorite.roslyn".into(),
        file: "Sorite.Roslyn.dll".into(),
        path: None,
        version: EXTENSION_VERSION.into(),
        servers: EXTENSION_SERVERS.iter().map(|v| (*v).into()).collect(),
        contract: EXTENSION_CONTRACT,
        hello: "Sorite.Roslyn.SoriteHelloHandler".into(),
        queries: "Sorite.Roslyn.SoriteQueryHandler".into(),
    }
}

/// The most projects named one by one, for a folder without exactly one
/// solution.
const MAX_PROJECTS: usize = 500;

/// How the server is started. Its telemetry is off, and so is everything
/// that would run or download something Sorite did not ask for: restoring
/// packages, projects made up for single files, and fetching sources.
pub fn server() -> ServerConfig {
    let mut config = ServerConfig::new(
        ID,
        ID,
        &[
            "--stdio",
            "--telemetryLevel",
            "off",
            "--logLevel",
            "Warning",
        ],
    )
    .inheriting(&["DOTNET_", "NUGET_"])
    .needing(&["dotnet-runtime"])
    // The service stays starting until the server reports its projects
    // loaded (`ServerStartup::ready`, filled by `open_project`).
    .ready_when(ide_language_api::ServerReadiness::Running);
    config.settings = Some(json!({
        "projects": {
            "dotnet_enable_automatic_restore": false,
            "dotnet_enable_file_based_programs": false,
        },
        "navigation": {
            "dotnet_navigate_to_source_link_and_embedded_sources": false,
        },
    }));
    config.startup = Some(ServerStartup {
        extension: Some(extension()),
        ..Default::default()
    });
    config
}

/// Name the solution to open, or every project when the folder has none
/// or several (so no solution is guessed and every file has a project).
pub fn open_project(project: &ProjectDescriptor, server: &mut ServerConfig) {
    // A project file listed by a solution may lie outside the folder; it is
    // then named from the workspace root and opened by its solution only.
    let uri = |package: &Option<String>| {
        let package = package.as_deref().filter(|p| !p.starts_with('/'))?;
        file_uri(&project.root.join(Path::new(package)))
    };
    let solutions: Vec<String> = project
        .targets
        .iter()
        .filter(|t| t.kind == TargetKind::Solution)
        .filter_map(|t| uri(&t.package))
        .collect();
    let open = if let [solution] = solutions.as_slice() {
        ("solution/open".to_owned(), json!({ "solution": solution }))
    } else {
        let mut projects: Vec<String> = project
            .targets
            .iter()
            .filter(|t| t.kind != TargetKind::Solution)
            .filter_map(|t| uri(&t.package))
            .collect();
        projects.dedup();
        projects.truncate(MAX_PROJECTS);
        if projects.is_empty() {
            return;
        }
        ("project/open".to_owned(), json!({ "projects": projects }))
    };
    let startup = server.startup.get_or_insert_default();
    startup.notify = vec![open];
    startup.ready = Some("workspace/projectInitializationComplete".into());
}

const NESTED: &str = "The Roslyn language server groups this behind a client-side menu command that Sorite does not run (experimental server)";

const fn titled(titles: &'static [&'static str]) -> Mechanism {
    Mechanism::CodeAction { kinds: &[], titles }
}

/// What the server offers from the refactoring catalogue, unmodified.
pub const TABLE: &[E] = &[
    E::new(
        O::RenameSymbol,
        Mechanism::Rename,
        S::Verified,
        "Renames across every project of the solution",
    ),
    E::unsupported(
        O::MoveFile,
        "The Roslyn language server does not update references when a file moves",
    ),
    E::new(
        O::MoveSymbol,
        titled(&["move type to "]),
        S::Partial,
        "Moving a type to its own file",
    ),
    E::unsupported(O::ExtractVariable, NESTED),
    E::unsupported(O::ExtractConstant, NESTED),
    E::new(
        O::ExtractFunction,
        titled(&["extract method", "extract local function"]),
        S::Verified,
        "",
    ),
    E::new(
        O::ExtractType,
        titled(&["extract interface", "extract base class"]),
        S::Partial,
        "Roslyn asks for options in a dialog; the defaults are used",
    ),
    E::unsupported(O::IntroduceParameter, NESTED),
    E::new(
        O::Inline,
        titled(&["inline temporary variable", "inline '"]),
        S::Verified,
        "Local variables; methods where Roslyn offers it",
    ),
    E::unsupported(
        O::ChangeSignature,
        "The unmodified Roslyn language server does not offer change signature",
    ),
    E::unsupported(O::SafeDelete, NO_SAFE_DELETE),
    E::unsupported(
        O::OrganizeImports,
        "The Roslyn language server offers no organize-imports action",
    ),
    E::new(
        O::Convert,
        titled(&["convert ", "use "]),
        S::Partial,
        "Whatever conversion Roslyn offers at the caret",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use ide_language_api::prelude::{LanguageId, ProjectTarget};
    use ide_language_api::support::builtin_id;

    fn target(kind: TargetKind, package: &str) -> ProjectTarget {
        ProjectTarget {
            name: package.into(),
            kind,
            package: Some(package.into()),
            ..Default::default()
        }
    }

    fn opened(targets: Vec<ProjectTarget>) -> Option<(String, serde_json::Value)> {
        let root = std::env::temp_dir().join("my shop");
        let project = ProjectDescriptor {
            id: "x".into(),
            provider: builtin_id("sorite.csharp/project"),
            root,
            language: LanguageId::new("csharp"),
            targets,
            toolchain: None,
            model: Default::default(),
        };
        let mut config = server();
        open_project(&project, &mut config);
        let startup = config.startup.unwrap();
        assert_eq!(startup.extension, Some(extension()), "kept");
        (!startup.notify.is_empty()).then(|| {
            let mut s = startup;
            assert_eq!(
                s.ready.as_deref(),
                Some("workspace/projectInitializationComplete")
            );
            s.notify.remove(0)
        })
    }

    #[test]
    fn telemetry_and_unasked_restores_are_off_and_no_extension_is_loaded() {
        let config = server();
        assert!(
            config
                .args
                .windows(2)
                .any(|a| a == ["--telemetryLevel", "off"])
        );
        for never in ["--extension", "--daemon-mode", "--autoLoadProjects"] {
            assert!(!config.args.iter().any(|a| a == never), "{never}");
        }
        let settings = config.settings.unwrap();
        assert_eq!(
            settings["projects"]["dotnet_enable_automatic_restore"],
            false
        );
        assert_eq!(
            settings["projects"]["dotnet_enable_file_based_programs"],
            false
        );
    }

    #[test]
    fn the_extension_names_the_versions_its_sources_have() {
        let project = include_str!("../roslyn/src/Sorite.Roslyn.csproj");
        assert!(project.contains(&format!("<Version>{EXTENSION_VERSION}</Version>")));
        let contract = include_str!("../roslyn/src/Contract.cs");
        assert!(contract.contains(&format!("const int Version = {EXTENSION_CONTRACT};")));
        // Compiled against the release the tested servers are built from.
        let compiled = project
            .split("Workspaces\" Version=\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .unwrap();
        assert!(EXTENSION_SERVERS.iter().all(|s| s.starts_with(compiled)));
    }

    #[test]
    fn one_solution_is_opened_and_otherwise_every_project() {
        let app = || target(TargetKind::Binary, "App/App.csproj");
        let lib = || target(TargetKind::Library, "Lib/Lib.csproj");
        let (method, params) = opened(vec![
            target(TargetKind::Solution, "Shop.slnx"),
            app(),
            lib(),
        ])
        .unwrap();
        assert_eq!(method, "solution/open");
        assert!(
            params["solution"]
                .as_str()
                .unwrap()
                .ends_with("/my%20shop/Shop.slnx"),
            "{params}"
        );
        for targets in [
            vec![app(), lib()],
            vec![
                target(TargetKind::Solution, "A.sln"),
                target(TargetKind::Solution, "B.sln"),
                app(),
                lib(),
            ],
        ] {
            let (method, params) = opened(targets).unwrap();
            assert_eq!(method, "project/open");
            assert_eq!(params["projects"].as_array().unwrap().len(), 2);
        }
        assert_eq!(opened(Vec::new()), None, "nothing to wait for");
    }
}
