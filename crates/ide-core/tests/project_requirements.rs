//! Project requirements and their resolution in the core (Phase 3 task
//! 013B): a .NET 8 project keeps its SDK while a service that needs .NET
//! 10 gets its own runtime and environment; choices are saved in the
//! user's configuration; edits to a version file are picked up.
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::project_requirements::RequirementsView;
use ide_core::{Ide, IdeOptions};
use ide_toolchains::requirements::{Constraint, Outcome, Requirement, RequirementSource, Role};
use ide_toolchains::{Arch, Host, Os};

fn exe(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

struct Fixture {
    dir: tempfile::TempDir,
    ws: PathBuf,
    dotnet: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
        let dotnet = base.join("home/.dotnet");
        exe(&dotnet.join("dotnet"));
        for sdk in ["8.0.404", "10.0.100"] {
            fs::create_dir_all(dotnet.join("sdk").join(sdk)).unwrap();
        }
        for rt in ["8.0.11", "10.0.1"] {
            fs::create_dir_all(dotnet.join("shared/Microsoft.NETCore.App").join(rt)).unwrap();
        }
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        fs::write(
            ws.join("app.csproj"),
            "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFramework>net8.0</TargetFramework></PropertyGroup></Project>",
        )
        .unwrap();
        fs::write(
            ws.join("global.json"),
            r#"{"sdk":{"version":"8.0.400","rollForward":"latestFeature"}}"#,
        )
        .unwrap();
        Self { dir, ws, dotnet }
    }

    fn config(&self) -> PathBuf {
        self.dir.path().join("config")
    }

    fn ide(&self) -> Ide {
        let mut options = IdeOptions::new(ConfigPaths::at(self.config()));
        let env = std::collections::BTreeMap::from([("PATH".to_owned(), String::new())]);
        let home = self.dotnet.parent().unwrap().to_path_buf();
        let mut host = Host::new(Os::current(), Arch::current(), Some(home), env);
        host.system_root = Some(self.dir.path().join("system-root"));
        options.toolchain_host = Some(host);
        let mut ide = Ide::new(options);
        ide.open_workspace(&self.ws).unwrap();
        ide.request_projects().unwrap();
        ide
    }
}

fn settled(ide: &mut Ide, mut done: impl FnMut(&RequirementsView) -> bool) -> RequirementsView {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        let view = ide.project_toolchains();
        if !view.reading && done(&view) {
            return view;
        }
        assert!(
            Instant::now() < deadline,
            "requirements never settled: {view:#?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn chosen_version<'a>(view: &'a RequirementsView, tool: &str) -> Option<&'a str> {
    view.projects
        .first()?
        .resolutions
        .iter()
        .find(|r| r.requirement.tool == tool)
        .and_then(|r| r.chosen())
        .and_then(|i| i.version.as_deref())
}

#[test]
fn a_service_runtime_is_resolved_apart_from_the_projects_sdk() {
    let f = Fixture::new();
    let mut ide = f.ide();
    let view = settled(&mut ide, |v| {
        !v.projects.is_empty() && chosen_version(v, "dotnet-sdk").is_some()
    });
    let project = &view.projects[0];
    assert!(project.file_problems.is_empty(), "{project:#?}");
    // global.json 8.0.400 latestFeature: the 8.0 SDK, not 10.
    assert_eq!(chosen_version(&view, "dotnet-sdk"), Some("8.0.404"));
    assert_eq!(chosen_version(&view, "dotnet-runtime"), Some("8.0.11"));
    let sdk = project
        .resolutions
        .iter()
        .find(|r| r.requirement.tool == "dotnet-sdk")
        .unwrap();
    assert!(
        sdk.explanation.contains("global.json"),
        "{}",
        sdk.explanation
    );
    // The csproj's "SDK at least 8" agrees with the choice.
    let also = project
        .resolutions
        .iter()
        .filter(|r| r.requirement.tool == "dotnet-sdk")
        .nth(1)
        .unwrap();
    assert!(also.problems.is_empty() && also.explanation.contains("decides"));

    // A language server that needs .NET 10 gets it, in its own process
    // environment only.
    let service = Requirement {
        tool: "dotnet-runtime".into(),
        role: Role::Service,
        constraint: Constraint::Prefix("10.0".into()),
        source: RequirementSource::service("csharp-ls needs .NET 10"),
        architecture: None,
        components: Vec::new(),
    };
    let resolved = ide.resolve_service(&service);
    assert_eq!(
        resolved.chosen().unwrap().version.as_deref(),
        Some("10.0.1")
    );
    let env = ide.service_environment(&resolved).unwrap();
    assert!(
        env.contains(&("DOTNET_ROOT".to_owned(), f.dotnet.display().to_string())),
        "{env:?}"
    );
    // The project still builds with its own SDK.
    let after = ide.project_toolchains();
    assert_eq!(chosen_version(&after, "dotnet-sdk"), Some("8.0.404"));
}

#[test]
fn choices_are_saved_per_project_and_only_discovered_tools_can_be_chosen() {
    let f = Fixture::new();
    let mut ide = f.ide();
    let view = settled(&mut ide, |v| chosen_version(v, "dotnet-sdk").is_some());
    let project = view.projects[0].project.clone();
    let err = ide
        .select_project_tool(&project, "dotnet-sdk", Some(&f.ws.join("evil/dotnet")))
        .unwrap_err();
    assert!(err.contains("not a discovered"));
    ide.select_project_tool(&project, "dotnet-sdk", Some(&f.dotnet.join("dotnet")))
        .unwrap_or_else(|e| panic!("{e}"));
    let view = ide.project_toolchains();
    let sdk = &view.projects[0].resolutions[0];
    assert!(
        sdk.explanation.contains("you selected it"),
        "{}",
        sdk.explanation
    );
    let saved = fs::read_to_string(f.config().join("toolchains.toml")).unwrap();
    assert!(saved.contains("dotnet-sdk"), "{saved}");
    assert!(!f.config().starts_with(&f.ws));

    // A new session sees the saved choice.
    drop(ide);
    let mut again = f.ide();
    let view = settled(&mut again, |v| !v.projects.is_empty());
    assert!(
        view.projects[0].resolutions[0]
            .explanation
            .contains("you selected it")
    );
    again
        .select_project_tool(&project, "dotnet-sdk", None)
        .unwrap();
}

#[test]
fn editing_a_version_file_is_picked_up_and_conflicts_are_reported() {
    let f = Fixture::new();
    let mut ide = f.ide();
    settled(&mut ide, |v| {
        chosen_version(v, "dotnet-sdk") == Some("8.0.404")
    });
    // Now global.json asks for 10 while the csproj targets 8: allowed
    // (an SDK builds older targets), and the runtime stays 8.
    fs::write(
        f.ws.join("global.json"),
        r#"{"sdk":{"version":"10.0.100","rollForward":"disable"}}"#,
    )
    .unwrap();
    let view = settled(&mut ide, |v| {
        chosen_version(v, "dotnet-sdk") == Some("10.0.100")
    });
    assert_eq!(chosen_version(&view, "dotnet-runtime"), Some("8.0.11"));
    // A global.json that names an SDK nobody has: none, with the nearest.
    fs::write(
        f.ws.join("global.json"),
        r#"{"sdk":{"version":"9.0.100","rollForward":"disable"}}"#,
    )
    .unwrap();
    let view = settled(&mut ide, |v| {
        v.projects
            .first()
            .and_then(|p| p.resolutions.first())
            .is_some_and(|r| matches!(r.outcome, Outcome::None))
    });
    let none = &view.projects[0].resolutions[0];
    assert!(
        none.explanation.contains("no installed dotnet-sdk fits"),
        "{}",
        none.explanation
    );
    assert!(!none.nearest.is_empty());
}

/// What a project's file asks for beyond the version (P4-037): a missing
/// target is a problem of that project, with the command that adds it.
#[test]
fn a_component_the_project_asks_for_and_the_toolchain_lacks_is_a_problem() {
    let f = Fixture::new();
    let toolchain = f
        .dotnet
        .parent()
        .unwrap()
        .join(".rustup/toolchains/1.83.0-x86_64-unknown-linux-gnu");
    for file in ["bin/rustc", "bin/cargo", "bin/cargo-clippy"] {
        exe(&toolchain.join(file));
    }
    fs::write(
        f.ws.join("Cargo.toml"),
        "[package]\nname = \"a\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    let write = |targets: &str| {
        fs::write(
            f.ws.join("rust-toolchain.toml"),
            format!(
                "[toolchain]\nchannel = \"1.83.0\"\ncomponents = [\"clippy\"]\ntargets = [{targets}]\n"
            ),
        )
        .unwrap();
    };
    write("\"wasm32-unknown-unknown\"");
    let mut ide = f.ide();
    let rustc = |v: &RequirementsView| {
        v.projects
            .iter()
            .flat_map(|p| &p.resolutions)
            .find(|r| r.requirement.tool == "rustc" && r.chosen().is_some())
            .cloned()
    };
    let view = settled(&mut ide, |v| rustc(v).is_some());
    assert_eq!(
        rustc(&view).unwrap().problems,
        [
            "rustc 1.83.0: Not installed: the target wasm32-unknown-unknown (for compiling to it). \
             Run `rustup target add wasm32-unknown-unknown --toolchain \
             1.83.0-x86_64-unknown-linux-gnu`."
        ]
    );

    // Added and discovered again: nothing is wrong any more.
    fs::create_dir_all(toolchain.join("lib/rustlib/wasm32-unknown-unknown/lib")).unwrap();
    ide.toolchains_rediscover();
    let view = settled(&mut ide, |v| {
        rustc(v).is_some_and(|r| r.problems.is_empty())
    });
    assert!(rustc(&view).unwrap().problems.is_empty());
}

/// The file names the compiler; Cargo has to come from the same place, not
/// from the newest toolchain there is (AG-020, second review).
#[test]
fn cargo_comes_with_the_toolchain_the_project_asks_for() {
    let f = Fixture::new();
    let toolchains = f.dotnet.parent().unwrap().join(".rustup/toolchains");
    let bin = |version: &str| {
        let name = format!("{version}-x86_64-unknown-linux-gnu");
        toolchains.join(name).join("bin")
    };
    for version in ["1.83.0", "1.90.0"] {
        for tool in ["rustc", "cargo"] {
            exe(&bin(version).join(tool));
        }
    }
    let manifest = "[package]\nname = \"a\"\nversion = \"0.1.0\"\n";
    fs::write(f.ws.join("Cargo.toml"), manifest).unwrap();
    let file = "[toolchain]\nchannel = \"1.83.0\"\n";
    fs::write(f.ws.join("rust-toolchain.toml"), file).unwrap();
    let mut ide = f.ide();
    settled(&mut ide, |v| {
        v.projects
            .iter()
            .flat_map(|p| &p.resolutions)
            .any(|r| r.requirement.tool == "rustc" && r.chosen().is_some())
    });
    let ide_core::ProjectsState::Ready(report) = ide.projects() else {
        panic!("no projects");
    };
    let rust =
        |p: &&ide_core::languages::provider::ProjectDescriptor| p.language.as_str() == "rust";
    let project = report.projects.iter().find(rust).unwrap();
    let tools = ide.resolved_tools(&project.language, Some(project));
    assert_eq!(tools.get("rustc"), Some(&*bin("1.83.0").join("rustc")));
    assert_eq!(tools.get("cargo"), Some(&*bin("1.83.0").join("cargo")));
    // What a task finds first on its path.
    let folders = ide.task_environment(Some(project)).path;
    let first = folders.iter().find(|d| d.starts_with(&toolchains));
    assert_eq!(first, Some(&bin("1.83.0")));
}
