//! P4-035: run configurations from what framework support reads. A
//! launch profile, a development server or a package script becomes a
//! configuration the person can save, and a launch profile's values reach
//! the program the same way for Run and Debug. The ignored tests at the
//! end start real ASP.NET Core and Flask/Django programs.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::frameworks::ReportState;
use ide_core::run_sessions::{RunMode, RunSessionId};
use ide_core::runconfig::{EnvEntry, RunConfiguration, RunKind, Scope, Severity, check};
use ide_core::{Ide, IdeOptions, ProjectsState};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn wait(ide: &mut Ide, limit: u64, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(limit);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

fn fixture(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("shop");
    for (rel, text) in files {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.watch.native = false;
    // Tests never write to the person's own credential store.
    options.credentials = ide_core::credentials::CredentialChoice::Store(std::sync::Arc::new(
        ide_core::credentials::MemoryStore::default(),
    ));
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, 30, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

impl Fixture {
    /// The configurations the project of `file` offers, by the fact's name.
    fn offered(&mut self, file: &str) -> Vec<(String, RunConfiguration)> {
        let id = self
            .ide
            .framework_project_of(&self.root.join(file))
            .expect("the file's project");
        self.ide.request_framework_facts(&id).unwrap();
        wait(&mut self.ide, 30, "the framework scan", |ide| {
            ide.framework_report()
                .is_some_and(|r| r.state != ReportState::Running)
        });
        let report = self.ide.framework_report().unwrap().clone();
        let runnable: Vec<usize> = (0..report.facts.len())
            .filter(|i| report.facts[*i].run.is_some())
            .collect();
        runnable
            .into_iter()
            .map(|i| {
                let config = self.ide.framework_run_configuration(i).unwrap();
                let errors: Vec<_> = check(&config, Scope::Private)
                    .into_iter()
                    .filter(|i| i.severity == Severity::Error)
                    .collect();
                assert!(errors.is_empty(), "{errors:?}");
                (report.facts[i].name.clone(), config)
            })
            .collect()
    }

    fn save(&mut self, config: RunConfiguration) -> String {
        let id = config.id.clone();
        self.ide
            .save_run_configuration(config, Scope::Private, None)
            .unwrap();
        id
    }
}

const WEB: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
</Project>
"#;
const PROFILES: &str = "\u{feff}{ \"profiles\": {
  \"http\": { \"commandName\": \"Project\", \"commandLineArgs\": \"--seed \\\"two words\\\"\",
    \"applicationUrl\": \"http://127.0.0.1:0\",
    \"environmentVariables\": { \"ASPNETCORE_ENVIRONMENT\": \"Development\", \"SHOP_MODE\": \"profile\" } },
  \"IIS Express\": { \"commandName\": \"IISExpress\" }
} }";

#[test]
fn a_launch_profile_becomes_a_configuration_of_its_own_project() {
    let mut f = fixture(&[
        (
            "Shop.slnx",
            "<Solution><Project Path=\"A/A.csproj\" /><Project Path=\"B/B.csproj\" /></Solution>",
        ),
        ("A/A.csproj", WEB),
        (
            "A/Program.cs",
            "WebApplication.CreateBuilder(args).Build().Run();\n",
        ),
        ("B/B.csproj", WEB),
        (
            "B/Program.cs",
            "WebApplication.CreateBuilder(args).Build().Run();\n",
        ),
        ("B/Properties/launchSettings.json", PROFILES),
    ]);
    let offered = f.offered("B/Program.cs");
    // The IIS Express profile does not run the project: not offered.
    assert_eq!(offered.len(), 1, "{offered:?}");
    let (name, config) = offered.into_iter().next().unwrap();
    assert_eq!(name, "http");
    assert_eq!(config.kind, RunKind::Launch);
    assert_eq!(config.target.as_deref(), Some("B"));
    assert_eq!(config.launch_profile.as_deref(), Some("http"));
    assert!(config.env.is_empty(), "the profile stays in its file");
    let id = f.save(config.clone());
    let preview = f.ide.run_configuration_preview(&id, RunMode::Run).unwrap();
    assert!(
        preview.components[0]
            .notes
            .iter()
            .any(|n| n.contains("launch profile `http`")),
        "{:?}",
        preview.components[0].notes
    );
    // A profile that is not there, or that starts something else, refuses
    // before anything starts, in both modes.
    for (profile, why) in [
        ("https", "no launch profile"),
        ("IIS Express", "IISExpress"),
    ] {
        let mut wrong = config.clone();
        wrong.launch_profile = Some(profile.into());
        f.ide
            .save_run_configuration(wrong, Scope::Private, Some(&id))
            .unwrap();
        for mode in [RunMode::Run, RunMode::Debug] {
            let err = f.ide.start_run_configuration(&id, mode).unwrap_err();
            assert!(err.contains(why), "{err}");
        }
    }
    assert!(f.ide.run_sessions().is_empty());
}

#[test]
fn python_servers_run_as_modules_from_the_right_folder() {
    let mut f = fixture(&[
        (
            "pyproject.toml",
            "[project]\nname = \"shop\"\nversion = \"1\"\ndependencies = [\"flask>=3\", \"django>=6\", \"fastapi>=0.168\"]\n",
        ),
        (
            "web/app.py",
            "from flask import Flask\napp = Flask(__name__)\n",
        ),
        (
            "api/main.py",
            "from fastapi import FastAPI\napp = FastAPI()\n",
        ),
        ("site/manage.py", "import django\n"),
    ]);
    let mut offered: Vec<_> = f
        .offered("web/app.py")
        .into_iter()
        .map(|(_, c)| (c.name, c.module.unwrap(), c.args, c.cwd))
        .collect();
    offered.sort();
    let args = |list: &[&str]| -> Vec<String> { list.iter().map(|a| (*a).into()).collect() };
    assert_eq!(
        offered,
        vec![
            (
                "fastapi dev api/main.py".into(),
                "fastapi".into(),
                args(&["dev", "api/main.py"]),
                None
            ),
            (
                "flask --app web.app run".into(),
                "flask".into(),
                args(&["--app", "web.app", "run"]),
                None
            ),
            (
                "manage.py runserver".into(),
                "manage".into(),
                args(&["runserver"]),
                Some("site".into())
            ),
        ]
    );
}

#[test]
fn each_package_script_starts_itself() {
    let mut f = fixture(&[(
        "package.json",
        r#"{ "name": "shop", "main": "index.js", "scripts": {
            "dev": "vite", "start": "node index.js", "build": "vite build",
            "test": "vitest", "lint": "eslint ." } }"#,
    )]);
    let offered: Vec<_> = f
        .offered("package.json")
        .into_iter()
        .map(|(_, c)| (c.name, c.kind, c.target.unwrap()))
        .collect();
    assert_eq!(
        offered,
        vec![
            ("dev".into(), RunKind::Launch, "script:.:dev".into()),
            ("start".into(), RunKind::Launch, "script:.:start".into()),
            ("build".into(), RunKind::Build, "script:.:build".into()),
            ("test".into(), RunKind::Test, "script:.:test".into()),
        ]
    );
    // "From Your Projects" named the package for every script, so each of
    // them started the first one.
    let suggested: Vec<_> = f
        .ide
        .run_configuration_suggestions()
        .into_iter()
        .filter(|c| c.kind == RunKind::Launch)
        .collect();
    let started: Vec<String> = suggested
        .into_iter()
        .map(|c| {
            let id = f.save(c);
            let p = f.ide.run_configuration_preview(&id, RunMode::Run).unwrap();
            p.components[0].program.clone()
        })
        .collect();
    assert_eq!(
        started,
        vec!["launch task `script:.:dev`", "launch task `script:.:start`"]
    );
    assert!(
        f.ide
            .run_configuration_suggestions()
            .iter()
            .all(|c| c.kind != RunKind::Launch),
        "saved suggestions are not offered again"
    );
}

fn output(ide: &Ide, session: &RunSessionId) -> String {
    ide.run_session(session).unwrap().components[0]
        .runs
        .iter()
        .filter_map(|r| ide.task_output(*r, ide_core::languages::provider::OutputStream::Stdout))
        .collect()
}

/// Run really gets the profile's values, the configuration's own variable
/// wins, and `dotnet run` applies no profile of its own.
#[test]
#[ignore = "requires the .NET SDK (10 or later)"]
fn a_real_program_gets_the_profile() {
    let mut f = fixture(&[
        ("Shop.csproj", &WEB.replace("net10.0", &tfm())),
        (
            "Program.cs",
            "using System;\nforeach (var n in new[] { \"ASPNETCORE_ENVIRONMENT\", \"ASPNETCORE_URLS\", \"SHOP_MODE\", \"DOTNET_LAUNCH_PROFILE\" })\n    Console.WriteLine($\"{n}={Environment.GetEnvironmentVariable(n)}\");\nConsole.WriteLine(\"args=\" + string.Join('|', args));\n",
        ),
        ("Properties/launchSettings.json", PROFILES),
    ]);
    let (_, mut config) = f.offered("Program.cs").remove(0);
    config.env = vec![EnvEntry::text("SHOP_MODE", "mine")];
    let id = f.save(config);
    let session = f.ide.start_run_configuration(&id, RunMode::Run).unwrap();
    wait(&mut f.ide, 180, "the program", |ide| {
        ide.run_session(&session).unwrap().is_finished()
    });
    let text = output(&f.ide, &session);
    for line in [
        "ASPNETCORE_ENVIRONMENT=Development",
        "ASPNETCORE_URLS=http://127.0.0.1:0",
        "SHOP_MODE=mine",
        "DOTNET_LAUNCH_PROFILE=http",
        "args=--seed|two words",
    ] {
        assert!(text.contains(line), "{line} in:\n{text}");
    }
}

fn tfm() -> String {
    std::env::var("SORITE_TEST_TFM").unwrap_or_else(|_| "net10.0".into())
}

/// The three development servers really start from what is offered.
/// `SORITE_WEB_VENV` is a virtual environment with Flask and Django.
#[test]
#[ignore = "requires a virtual environment with Flask and Django (SORITE_WEB_VENV)"]
fn real_python_servers_start() {
    let Some(venv) = std::env::var_os("SORITE_WEB_VENV") else {
        panic!("set SORITE_WEB_VENV");
    };
    let mut f = fixture(&[
        (
            "pyproject.toml",
            "[project]\nname = \"shop\"\nversion = \"1\"\ndependencies = [\"flask>=3\", \"django>=5\"]\n",
        ),
        ("web/__init__.py", ""),
        (
            "web/app.py",
            "from flask import Flask\napp = Flask(__name__)\n",
        ),
        (
            "site/conf.py",
            "SECRET_KEY = \"x\"\nDEBUG = True\nROOT_URLCONF = \"urls\"\n",
        ),
        ("site/urls.py", "urlpatterns = []\n"),
        (
            "site/manage.py",
            "import os, sys\nfrom django.core.management import execute_from_command_line\nos.environ.setdefault(\"DJANGO_SETTINGS_MODULE\", \"conf\")\nif __name__ == \"__main__\":\n    execute_from_command_line(sys.argv)\n",
        ),
    ]);
    let python = Path::new(&venv).join(if cfg!(windows) { "Scripts" } else { "bin" });
    // The system's folders and not all of PATH: a hosted Windows machine's is
    // longer than a run configuration holds (CI 51934386120).
    let system = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .filter(|p| {
            let p = p.to_string_lossy().to_lowercase();
            ["/usr/bin", "/bin", r"c:\windows\system32", r"c:\windows"].contains(&&*p)
        })
        .collect::<Vec<_>>();
    let path = std::env::join_paths(std::iter::once(python).chain(system))
        .unwrap()
        .into_string()
        .unwrap();
    for (_, mut config) in f.offered("web/app.py") {
        // The servers pick a free port; output is not held back.
        match config.module.as_deref() {
            Some("flask") => config.args.push("--port=0".into()),
            _ => config.args.push("127.0.0.1:0".into()),
        }
        config.env = vec![
            EnvEntry::text("PYTHONUNBUFFERED", "1"),
            EnvEntry::text("PATH", path.clone()),
            EnvEntry::text("VIRTUAL_ENV", Path::new(&venv).display().to_string()),
        ];
        let name = config.name.clone();
        let id = f.save(config);
        let session = f.ide.start_run_configuration(&id, RunMode::Run).unwrap();
        let everything = |ide: &Ide| {
            use ide_core::languages::provider::OutputStream::{Stderr, Stdout};
            ide.run_session(&session).unwrap().components[0]
                .runs
                .iter()
                .flat_map(|r| [ide.task_output(*r, Stdout), ide.task_output(*r, Stderr)])
                .flatten()
                .collect::<String>()
        };
        wait(&mut f.ide, 60, &name, |ide| {
            let text = everything(ide);
            assert!(
                !ide.run_session(&session).unwrap().is_finished(),
                "{name} ended:\n{text}"
            );
            text.contains("Running on http") || text.contains("development server at http")
        });
        f.ide.stop_run_session(&session).unwrap();
        wait(&mut f.ide, 30, "the stop", |ide| {
            ide.run_session(&session).unwrap().is_finished()
        });
    }
}
