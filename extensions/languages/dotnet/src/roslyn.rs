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

use ide_language_api::DocumentContexts;
use ide_language_api::prelude::{
    ExperimentalServer, ProjectDescriptor, ServerConfig, ServerExtension, ServerStartup, TargetKind,
};
use ide_language_api::refactoring::{
    ActionGroups, InnerAction, Mechanism, NO_SAFE_DELETE, RefactorEntry as E, RefactorOp as O,
    Support as S,
};
use ide_language_api::uri::file_uri;
use serde_json::{Value, json};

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

/// Follow the selected target framework and configuration (P4-037).
///
/// - **Target framework** (`App net10.0`): each request names the project
///   context of that framework. The server has every framework loaded, so
///   nothing restarts. Measured with [`EXTENSION_SERVERS`]; the requests are
///   Visual Studio's additions to the protocol, not a documented contract,
///   and a server without them answers with its default, which is reported.
/// - **Configuration** (`Release`): MSBuild reads it from the server's
///   environment when it loads the projects.
pub fn apply_selection(
    project: &ProjectDescriptor,
    selected: &[(String, String)],
    server: &mut ServerConfig,
) -> Vec<String> {
    let mut honoured = Vec::new();
    for (key, value) in selected {
        match key.as_str() {
            "project.variant" => {
                let Some(wanted) = context_label(project, value) else {
                    continue;
                };
                server.startup.get_or_insert_default().context = Some(DocumentContexts {
                    list: "textDocument/_vs_getProjectContexts".into(),
                    parameter: "_vs_textDocument".into(),
                    items: "_vs_projectContexts".into(),
                    label: "_vs_label".into(),
                    member: "_vs_projectContext".into(),
                    wanted,
                });
            }
            "project.configuration" => {
                server.env.retain(|(name, _)| name != "Configuration");
                server.env.push(("Configuration".into(), value.clone()));
            }
            _ => continue,
        }
        honoured.push(key.clone());
    }
    honoured
}

/// The server's name for a variant: `App net10.0` is `App (net10.0)`.
fn context_label(project: &ProjectDescriptor, variant: &str) -> Option<String> {
    let known = project.model.variants.iter().find(|v| v.name == variant)?;
    let target = known.target.as_deref()?;
    let framework = variant.strip_prefix(target)?.trim();
    (!framework.is_empty()).then(|| format!("{target} ({framework})"))
}

/// The commands the server gives entries whose menu its client opens.
const NESTED: &str = "roslyn.client.nestedCodeAction";
const FIX_ALL: &str = "roslyn.client.fixAllCodeAction";

/// Entries such as Introduce local and Fix All, as version
/// 5.13.0-1.26514.10 sends them. The unmodified server reports no version,
/// so an entry counts only when all of it has the known shape.
pub const ACTION_GROUPS: ActionGroups = ActionGroups {
    commands: &[NESTED, FIX_ALL],
    open: inner_actions,
};

/// Most actions one entry may hold.
const MAX_INNER: usize = 200;

/// The scopes of a Fix All, smallest first, as people name them.
const FIX_ALL_SCOPES: [(&str, &str); 5] = [
    ("ContainingMember", "In this member"),
    ("ContainingType", "In this type"),
    ("Document", "In this file"),
    ("Project", "In this project"),
    ("Solution", "In the whole solution"),
];

fn inner_actions(command: &str, arguments: &[Value]) -> Result<Vec<InnerAction>, String> {
    let [group] = arguments else {
        return Err("it has no single argument".into());
    };
    let path = |data: &Value| -> Option<Vec<String>> {
        let path: Option<Vec<String>> = data["CodeActionPath"]
            .as_array()?
            .iter()
            .map(|p| p.as_str().map(str::to_owned))
            .collect();
        path.filter(|p| !p.is_empty() && data["TextDocument"]["uri"].is_string())
    };
    let outer = path(group).ok_or("its place in the menu is missing")?;
    let actions = match command {
        NESTED => group["NestedCodeActions"]
            .as_array()
            .ok_or("its actions are missing")?
            .iter()
            .take(MAX_INNER)
            .map(|action| {
                let inside = path(&action["data"])
                    .filter(|p| p.len() > outer.len() && p.starts_with(&outer))
                    .filter(|_| action["data"]["TextDocument"] == group["TextDocument"])
                    .filter(|_| action["title"].is_string() && action.get("command").is_none())
                    .ok_or("one of its actions is not as expected")?;
                Ok(InnerAction {
                    title: inside[outer.len()..].join(" › "),
                    action: action.clone(),
                    fix_all: false,
                })
            })
            .collect::<Result<Vec<_>, String>>()?,
        FIX_ALL => {
            let flavours = group["FixAllFlavors"]
                .as_array()
                .ok_or("its scopes are missing")?;
            if let Some(unknown) = flavours
                .iter()
                .find(|f| !FIX_ALL_SCOPES.iter().any(|(id, _)| *f == id))
            {
                return Err(format!("the scope {unknown} is not known"));
            }
            let title = group["UniqueIdentifier"]
                .as_str()
                .ok_or("its title is missing")?;
            FIX_ALL_SCOPES
                .iter()
                .filter(|(id, _)| flavours.iter().any(|f| f == id))
                .map(|(id, label)| InnerAction {
                    title: (*label).to_owned(),
                    action: json!({ "title": title, "data": group, "scope": id }),
                    fix_all: true,
                })
                .collect()
        }
        _ => return Err("the command is not known".into()),
    };
    if actions.is_empty() {
        return Err("it is empty".into());
    }
    Ok(actions)
}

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
    E::new(
        O::ExtractVariable,
        titled(&["introduce local"]),
        S::Verified,
        "One occurrence or all of them",
    ),
    E::new(
        O::ExtractConstant,
        titled(&["introduce constant"]),
        S::Verified,
        "In the type or the method; one occurrence or all of them",
    ),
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
    E::new(
        O::IntroduceParameter,
        titled(&["introduce parameter"]),
        S::Verified,
        "Updates the call sites, or adds a method or an overload",
    ),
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

    fn entry(name: &str, path: &[&str]) -> Value {
        json!({ "UniqueIdentifier": name, "CustomTags": [], "CodeActionPath": path,
                "TextDocument": { "uri": "file:///w/Calc.cs" } })
    }

    fn nested() -> Value {
        let mut group = entry("Suppress", &["Suppress"]);
        group["NestedCodeActions"] = json!([
            { "title": "None", "kind": "quickfix", "data": entry("None", &["Suppress", "Severity", "None"]) },
        ]);
        group
    }

    #[test]
    fn grouped_actions_are_listed_as_the_server_sends_them() {
        let inner = inner_actions(NESTED, &[nested()]).unwrap();
        assert_eq!(inner[0].title, "Severity › None");
        assert_eq!(inner[0].action, nested()["NestedCodeActions"][0], "as sent");
        assert!(!inner[0].fix_all);

        let mut all = entry("Fix All: x", &["x"]);
        all["FixAllFlavors"] = json!(["Solution", "Document", "ContainingMember"]);
        let inner = inner_actions(FIX_ALL, &[all]).unwrap();
        let titles: Vec<&str> = inner.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(
            titles,
            ["In this member", "In this file", "In the whole solution"]
        );
        assert_eq!(inner[1].action["scope"], "Document");
        assert_eq!(inner[1].action["title"], "Fix All: x");
        assert!(inner[1].fix_all);
    }

    #[test]
    fn an_unknown_shape_is_refused_whole() {
        type Change = fn(&mut Value);
        let changes: [Change; 8] = [
            |g| g["NestedCodeActions"] = json!([]),
            |g| g["NestedCodeActions"] = json!({}),
            |g| g["CodeActionPath"] = json!("Suppress"),
            |g| g["NestedCodeActions"][0]["data"]["CodeActionPath"] = json!(["Other", "None"]),
            |g| g["NestedCodeActions"][0]["data"]["TextDocument"]["uri"] = json!("file:///w/B.cs"),
            |g| g["NestedCodeActions"][0]["data"] = json!(null),
            |g| g["NestedCodeActions"][0]["title"] = json!(1),
            |g| g["NestedCodeActions"][0]["command"] = json!({ "command": "x" }),
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut group = nested();
            change(&mut group);
            assert!(inner_actions(NESTED, &[group]).is_err(), "change {i}");
        }
        assert!(inner_actions(NESTED, &[]).is_err());
        assert!(inner_actions("roslyn.client.other", &[nested()]).is_err());
        let mut all = entry("Fix All: x", &["x"]);
        all["FixAllFlavors"] = json!(["Document", "Universe"]);
        assert!(inner_actions(FIX_ALL, &[all]).is_err());
    }

    #[test]
    fn a_selected_framework_and_configuration_reach_the_server() {
        let mut project = ProjectDescriptor {
            id: "x".into(),
            provider: builtin_id("sorite.csharp/project"),
            root: std::env::temp_dir(),
            language: LanguageId::new("csharp"),
            targets: Vec::new(),
            toolchain: None,
            model: Default::default(),
        };
        project.model.variants = vec![ide_language_api::project_model::Variant {
            name: "Shop.App net10.0".into(),
            target: Some("Shop.App".into()),
            ..Default::default()
        }];
        let pick = |key: &str, value: &str| (key.to_owned(), value.to_owned());
        let selected = [
            pick("project.variant", "Shop.App net10.0"),
            pick("project.configuration", "Release"),
        ];
        let mut config = server();
        let honoured = apply_selection(&project, &selected, &mut config);
        assert_eq!(honoured, ["project.variant", "project.configuration"]);
        let context = config.startup.as_ref().unwrap().context.as_ref().unwrap();
        assert_eq!(context.wanted, "Shop.App (net10.0)");
        assert_eq!(config.env, [pick("Configuration", "Release")]);
        // Applying it again changes nothing, which is how the host sees
        // that a process was started with it.
        let once = config.clone();
        apply_selection(&project, &selected, &mut config);
        assert_eq!(config, once);
        // A framework no longer declared is not claimed as followed.
        let gone = [pick("project.variant", "Shop.App net7.0")];
        assert!(apply_selection(&project, &gone, &mut server()).is_empty());
    }
}
