//! Run configurations against real tools (Phase 3 018): a .NET API and
//! a TypeScript frontend started as one compound, the frontend only
//! after the API prints that it is listening; a secret passed to the
//! API and masked in its output; Stop ending both; and a failing API
//! leaving the frontend unstarted, with the failure visible.
//!
//! The tests need the .NET SDK (10 or newer) and Node.js 22.6 or newer
//! (TypeScript is run with `--experimental-strip-types`, so nothing is
//! installed from the network). They are opt-in:
//! `cargo test -p ide-core --test run_configs_real -- --ignored --test-threads=1`.
//! CI runs them in the real-toolchains job.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::provider::OutputStream;
use ide_core::run_sessions::{ComponentState, RunMode, RunSessionId};
use ide_core::runconfig::{
    Component, EnvEntry, EnvEntryValue, Readiness, RunConfiguration, RunKind, Scope,
};
use ide_core::{Ide, IdeOptions, ProjectsState};

const API_PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net10.0</TargetFramework></PropertyGroup>
</Project>
"#;

const API_PROGRAM: &str = "using System;
using System.Threading;

if (Environment.GetEnvironmentVariable(\"SHOP_FAIL\") == \"1\")
{
    Console.Error.WriteLine(\"database unreachable\");
    return 3;
}
Console.WriteLine($\"key={Environment.GetEnvironmentVariable(\"SHOP_API_KEY\")}\");
Console.WriteLine(\"Now listening on http://localhost:5099\");
Thread.Sleep(Timeout.Infinite);
return 0;
";

const WEB_PACKAGE: &str = r#"{ "name": "shop-web", "version": "1.0.0", "private": true,
  "scripts": { "dev": "node --experimental-strip-types --no-warnings src/main.ts" } }
"#;

const WEB_MAIN: &str = "const port: number = 5173;
console.log(`frontend ready on ${port}`);
setInterval(() => {}, 1000);
";

const SECRET: &str = "s3cr3t-api-key-value";

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shop");
    for (rel, text) in [
        ("api/Api.csproj", API_PROJECT),
        ("api/Program.cs", API_PROGRAM),
        ("web/package.json", WEB_PACKAGE),
        ("web/src/main.ts", WEB_MAIN),
    ] {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    Fixture {
        root: ide_core::workspace::canonicalize(&root).unwrap(),
        config: dir.path().join("config"),
        _dir: dir,
    }
}

fn wait(ide: &mut Ide, what: &str, limit: Duration, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + limit;
    loop {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {:?}",
            ide.run_sessions()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn ide(f: &Fixture) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    // Tests never write to the person's own credential store.
    options.credentials = ide_core::credentials::CredentialChoice::Store(std::sync::Arc::new(
        ide_core::credentials::MemoryStore::default(),
    ));
    let mut ide = Ide::new(options);
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.request_projects().unwrap();
    wait(
        &mut ide,
        "project discovery",
        Duration::from_secs(60),
        |ide| matches!(ide.projects(), ProjectsState::Ready(_)),
    );
    ide
}

fn project(ide: &Ide, language: &str) -> String {
    let ProjectsState::Ready(report) = ide.projects() else {
        unreachable!()
    };
    report
        .projects
        .iter()
        .find(|p| p.language.as_str() == language)
        .unwrap_or_else(|| panic!("no {language} project in {:?}", report.projects))
        .id
        .clone()
}

/// Saves `api`, `web` and the compound `shop`; the API fails when
/// `fail` is set.
fn configure(ide: &mut Ide, fail: bool) {
    let mut api = RunConfiguration::new("api", "API", RunKind::Launch);
    api.project = Some(project(ide, "csharp"));
    api.target = Some("Api".into());
    api.env = vec![EnvEntry {
        name: "SHOP_API_KEY".into(),
        value: EnvEntryValue::Secret("shop-api-key".into()),
    }];
    if fail {
        api.env.push(EnvEntry {
            name: "SHOP_FAIL".into(),
            value: EnvEntryValue::Value("1".into()),
        });
    }
    let mut web =
        RunConfiguration::new("web", "Frontend", RunKind::Provider("script:.:dev".into()));
    web.project = Some(project(ide, "javascript"));
    let mut shop = RunConfiguration::new("shop", "API + frontend", RunKind::Compound);
    shop.components = vec![
        Component {
            configuration: "api".into(),
            after: Vec::new(),
            ready: Readiness::Output("Now listening".into()),
            timeout: None,
        },
        Component {
            configuration: "web".into(),
            after: vec!["api".into()],
            ready: Readiness::Output("frontend ready".into()),
            timeout: None,
        },
    ];
    ide.set_run_secret("shop-api-key", Some(SECRET.into()))
        .unwrap();
    for config in [api, web, shop] {
        let id = config.id.clone();
        let replacing = ide.run_configuration(&id).is_some().then_some(id);
        ide.save_run_configuration(config, Scope::Private, replacing.as_deref())
            .unwrap();
    }
    ide.select_run_configuration("shop").unwrap();
}

fn states(ide: &Ide, session: &RunSessionId) -> Vec<ComponentState> {
    ide.run_session(session)
        .unwrap()
        .components
        .iter()
        .map(|c| c.state.clone())
        .collect()
}

fn output(ide: &Ide, session: &RunSessionId, component: usize) -> String {
    let session = ide.run_session(session).unwrap();
    session.components[component]
        .runs
        .iter()
        .map(|run| {
            format!(
                "{}\n{}",
                ide.task_output(*run, OutputStream::Stdout).unwrap(),
                ide.task_output(*run, OutputStream::Stderr).unwrap()
            )
        })
        .collect()
}

#[test]
#[ignore = "requires the .NET SDK and Node.js 22.6 or newer"]
fn a_dotnet_api_and_a_typescript_frontend_run_as_one_compound_and_stop_together() {
    let f = fixture();
    let mut ide = ide(&f);
    configure(&mut ide, false);

    let preview = ide.run_configuration_preview("shop", RunMode::Run).unwrap();
    assert_eq!(preview.components.len(), 2, "{preview:?}");
    let shown = format!("{preview:?}");
    assert!(
        !shown.contains(SECRET),
        "the preview masks secrets: {shown}"
    );

    let session = ide.start_run_configuration("shop", RunMode::Run).unwrap();
    assert_eq!(
        states(&ide, &session)[1],
        ComponentState::Waiting,
        "the frontend waits for the API"
    );
    wait(
        &mut ide,
        "the API to listen",
        Duration::from_secs(300),
        |ide| states(ide, &session)[0] == ComponentState::Ready,
    );
    wait(&mut ide, "the frontend", Duration::from_secs(120), |ide| {
        states(ide, &session)[1] == ComponentState::Ready
    });
    let api = output(&ide, &session, 0);
    assert!(api.contains("Now listening"), "{api}");
    assert!(api.contains("key="), "{api}");
    assert!(!api.contains(SECRET), "the secret is masked: {api}");
    let web = output(&ide, &session, 1);
    assert!(web.contains("frontend ready on 5173"), "{web}");

    ide.stop_run_session(&session).unwrap();
    wait(&mut ide, "both to stop", Duration::from_secs(60), |ide| {
        let s = ide.run_session(&session).unwrap();
        s.is_finished()
            && s.components
                .iter()
                .flat_map(|c| &c.runs)
                .all(|r| ide.task_run(*r).is_some_and(|v| v.state.is_finished()))
    });
    assert_eq!(
        states(&ide, &session),
        [ComponentState::Cancelled, ComponentState::Cancelled]
    );
}

#[test]
#[ignore = "requires the .NET SDK and Node.js 22.6 or newer"]
fn a_failing_dotnet_api_leaves_the_frontend_unstarted_and_says_why() {
    let f = fixture();
    let mut ide = ide(&f);
    configure(&mut ide, true);

    let session = ide.start_run_configuration("shop", RunMode::Run).unwrap();
    wait(
        &mut ide,
        "the session to end",
        Duration::from_secs(300),
        |ide| ide.run_session(&session).unwrap().is_finished(),
    );
    let states = states(&ide, &session);
    assert!(
        matches!(&states[0], ComponentState::Failed(_)),
        "{states:?}"
    );
    assert!(states[1].is_finished(), "{states:?}");
    let s = ide.run_session(&session).unwrap();
    assert!(s.components[1].runs.is_empty(), "the frontend never ran");
    assert!(s.summary().contains("failed"), "{}", s.summary());
    let api = output(&ide, &session, 0);
    assert!(api.contains("database unreachable"), "{api}");

    // Fixing the configuration and running the last configuration again works.
    configure(&mut ide, false);
    let again = ide.rerun_last().unwrap();
    wait(
        &mut ide,
        "the API to listen",
        Duration::from_secs(300),
        |ide| {
            ide.run_session(&again)
                .is_some_and(|s| s.components[1].state == ComponentState::Ready)
        },
    );
    ide.stop_run_session(&again).unwrap();
}

/// The build configuration of a run configuration reaches Cargo and
/// MSBuild, and Debug finds what that build made (P4-037).
#[test]
#[ignore = "requires Cargo and the .NET SDK"]
fn a_release_configuration_builds_and_runs_release() {
    let f = fixture();
    for (rel, text) in [
        (
            "tool/Cargo.toml",
            "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n",
        ),
        (
            "tool/src/main.rs",
            "fn main() { println!(\"rust debug={}\", cfg!(debug_assertions)); }\n",
        ),
        (
            "api/Program.cs",
            "#if DEBUG\nSystem.Console.WriteLine(\"dotnet debug=true\");\n#else\nSystem.Console.WriteLine(\"dotnet debug=false\");\n#endif\n",
        ),
    ] {
        let path = f.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut ide = ide(&f);
    for (language, target, name, chosen, debug) in [
        ("rust", "tool/tool", "rust", None, "true"),
        ("rust", "tool/tool", "rust", Some("release"), "false"),
        ("csharp", "Api", "dotnet", None, "true"),
        ("csharp", "Api", "dotnet", Some("Release"), "false"),
    ] {
        let id = format!("{name}-{debug}");
        let mut config = RunConfiguration::new(&id, &id, RunKind::Launch);
        // A build writes files that make the last discovery out of date.
        ide.request_projects().unwrap();
        wait(&mut ide, "projects", Duration::from_secs(60), |ide| {
            matches!(ide.projects(), ProjectsState::Ready(_))
        });
        config.project = Some(project(&ide, language));
        config.target = Some(target.into());
        config.build_configuration = chosen.map(str::to_owned);
        ide.save_run_configuration(config, Scope::Private, None)
            .unwrap();
        let session = ide.start_run_configuration(&id, RunMode::Run).unwrap();
        wait(&mut ide, &id, Duration::from_secs(300), |ide| {
            ide.run_session(&session).unwrap().is_finished()
        });
        let out = output(&ide, &session, 0);
        assert!(
            out.contains(&format!("{name} debug={debug}")),
            "{id}: {out}"
        );
    }
    assert!(f.root.join("tool/target/release").is_dir());
    assert!(f.root.join("api/bin/Release").is_dir());
}
