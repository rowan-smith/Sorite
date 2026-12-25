//! Per-project toolchain choice: candidates are listed without running
//! anything, a choice is validated, saved in the user's configuration and
//! restored, and changing it restarts only the language service of that
//! project (the Rust service in the same folder keeps running).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::languages::LanguageId;
use ide_core::languages::lsp::{ServerConfig, ServiceState};
use ide_core::{Ide, IdeOptions, ProjectsState, SemanticStatus, ToolchainReach};

fn fake_server() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn venv_python(venv: &Path) -> PathBuf {
    if cfg!(windows) {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    }
}

struct Fixture {
    dir: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        // The workspace's own canonical form (macOS temp folders are links).
        let root = ide_core::workspace::canonicalize(dir.path())
            .unwrap()
            .join("mixed");
        write(
            &root,
            "Cargo.toml",
            "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        );
        write(&root, "src/main.rs", "fn main() {}\n");
        write(
            &root,
            "py/pyproject.toml",
            "[project]\nname = \"app\"\nversion = \"1.0\"\n",
        );
        write(&root, "py/app/__init__.py", "VALUE = 1\n");
        // A virtual environment as `python -m venv` lays it out; the
        // interpreter is a plain file and is never run by these tests.
        let base = dir.path().join("base-python");
        fs::create_dir_all(&base).unwrap();
        write(
            &root,
            "py/.venv/pyvenv.cfg",
            &format!("home = {}\nversion = 3.13.1\n", base.display()),
        );
        let python = venv_python(&root.join("py").join(".venv"));
        fs::create_dir_all(python.parent().unwrap()).unwrap();
        fs::write(&python, "").unwrap();
        // Another one, in a folder no convention names.
        let other = root.join("py").join("other-env");
        write(
            &root,
            "py/other-env/pyvenv.cfg",
            &format!("home = {}\nversion = 3.12.4\n", base.display()),
        );
        fs::create_dir_all(venv_python(&other).parent().unwrap()).unwrap();
        fs::write(venv_python(&other), "").unwrap();
        Fixture { dir, root }
    }

    fn log(&self, name: &str) -> PathBuf {
        self.dir.path().join(format!("{name}.log"))
    }

    fn ide(&self) -> Ide {
        let mut options = IdeOptions::new(ConfigPaths::at(self.dir.path().join("config")));
        let server = |id: &str, log: PathBuf, section: &str| ServerConfig {
            id: id.into(),
            command: fake_server(),
            args: vec![
                "--record".into(),
                log.to_string_lossy().into_owned(),
                "--after-init".into(),
                format!("ask-configuration:{section}"),
            ],
            settings: None,
            inherit_env: Vec::new(),
            runtimes: Vec::new(),
            runtime_gap: None,
            env: Vec::new(),
            initialization_options: None,
            approved: None,
            client_commands: Vec::new(),
            startup: None,
            save_check: None,
            readiness: ide_core::languages::lsp::ServerReadiness::Running,
        };
        options.server_overrides = vec![
            (
                LanguageId::new("rust"),
                Some(server("fake-rust", self.log("rust"), "rust-analyzer")),
            ),
            (
                LanguageId::new("python"),
                Some(server("fake-python", self.log("python"), "python")),
            ),
        ];
        let mut ide = Ide::new(options);
        ide.open_workspace(&self.root).unwrap();
        ide.set_workspace_trust(true).unwrap();
        ide.request_projects().unwrap();
        poll_until(&mut ide, "projects", |ide| {
            matches!(ide.projects(), ProjectsState::Ready(_))
        });
        ide
    }
}

fn poll_until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        ide.poll(Instant::now());
        if done(ide) {
            return;
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    panic!(
        "timed out waiting for {what}; services: {:?}",
        ide.service_statuses()
    );
}

fn running(ide: &Ide, id: ide_core::documents::DocumentId) -> bool {
    matches!(
        ide.language_status(id).semantic,
        SemanticStatus::Service {
            state: ServiceState::Running,
            ..
        }
    )
}

/// The recorded client messages of one server.
fn messages(log: &Path) -> Vec<serde_json::Value> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn initializations(log: &Path) -> usize {
    messages(log)
        .iter()
        .filter(|m| m["method"] == "initialize")
        .count()
}

/// The answers the client gave to the server's configuration requests.
fn configuration_answers(log: &Path) -> Vec<serde_json::Value> {
    messages(log)
        .into_iter()
        .filter(|m| m["id"] == "config-1" && m.get("result").is_some())
        .map(|m| m["result"][0].clone())
        .collect()
}

const PROJECT: &str = "sorite.python/project#py";

#[test]
fn choosing_an_interpreter_is_validated_saved_and_restarts_only_that_service() {
    let f = Fixture::new();
    let mut ide = f.ide();
    let rust = ide.open_file(&f.root.join("src/main.rs")).unwrap();
    let python = ide.open_file(&f.root.join("py/app/__init__.py")).unwrap();
    poll_until(&mut ide, "both servers", |ide| {
        running(ide, rust)
            && running(ide, python)
            && configuration_answers(&f.log("python")).len() == 1
    });
    assert_eq!(
        ide.service_root_of(python),
        Some(f.root.join("py").as_path())
    );
    let before = configuration_answers(&f.log("python"));
    assert!(before[0]["analysis"].is_object(), "{before:?}");
    // Nothing chosen yet: the project's own environment.
    let own = venv_python(&f.root.join("py").join(".venv"));
    assert_eq!(
        before[0]["pythonPath"].as_str().map(Path::new),
        Some(own.as_path())
    );
    assert_eq!(ide.default_toolchain(PROJECT), Some(own.clone()));
    let used = ide.toolchain_use(PROJECT).unwrap();
    assert!(!used.chosen);
    assert_eq!(used.service, ToolchainReach::Applied, "{used:?}");

    // Candidates come from the file system; the environment is found.
    let candidates = ide.toolchain_candidates(PROJECT);
    let found = candidates
        .iter()
        .find(|c| c.path == own)
        .unwrap_or_else(|| panic!("{candidates:?}"));
    assert_eq!(found.label, ".venv (Python 3.13.1)");
    assert!(found.problem.is_none());
    // One elsewhere is given by its path.
    let venv = venv_python(&f.root.join("py").join("other-env"));

    // Something that is not an interpreter is refused and nothing changes.
    let err = ide
        .select_toolchain(PROJECT, Some(&f.root.join("py/pyproject.toml")))
        .unwrap_err();
    assert!(
        err.contains("does not look like a Python interpreter"),
        "{err}"
    );
    assert_eq!(ide.selected_toolchain(PROJECT), None);

    ide.select_toolchain(PROJECT, Some(&venv)).unwrap();
    assert_eq!(ide.selected_toolchain(PROJECT), Some(venv.as_path()));
    poll_until(&mut ide, "the Python server to restart", |ide| {
        running(ide, python) && configuration_answers(&f.log("python")).len() == 2
    });
    let after = configuration_answers(&f.log("python"));
    assert_eq!(
        after[1]["pythonPath"].as_str().map(Path::new),
        Some(venv.as_path())
    );
    assert_eq!(initializations(&f.log("python")), 2);
    assert_eq!(initializations(&f.log("rust")), 1, "Rust is untouched");
    assert!(running(&ide, rust));

    // The AI project graph names the choice relative to the workspace.
    {
        use ide_core::ai::host::{AiHost, ContextRequest};
        ide.set_workspace_sharing(true).unwrap();
        let graph = ide.ai_context(&ContextRequest::Projects).unwrap().text;
        // Workspace paths are shown `/`-separated on every platform.
        let shown: Vec<_> = venv
            .strip_prefix(&f.root)
            .unwrap()
            .iter()
            .map(|c| c.to_string_lossy().into_owned())
            .collect();
        assert!(
            graph.contains(&format!("selected toolchain: {}", shown.join("/"))),
            "{graph}"
        );
        assert!(
            graph.contains("python 3.12.4 (selected environment)"),
            "{graph}"
        );
        assert!(!graph.contains(&f.root.display().to_string()), "{graph}");
    }

    let used = ide.toolchain_use(PROJECT).unwrap();
    assert!(used.chosen && used.problem.is_none(), "{used:?}");
    assert_eq!(used.service, ToolchainReach::Applied);

    // Choosing the same interpreter again restarts nothing.
    ide.select_toolchain(PROJECT, Some(&venv)).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    ide.poll(Instant::now());
    assert_eq!(initializations(&f.log("python")), 2);

    // The choice is the user's, kept outside the workspace and restored.
    let paths = ConfigPaths::at(f.dir.path().join("config"));
    let saved = fs::read_to_string(paths.toolchain_selections()).unwrap();
    assert!(saved.contains(PROJECT), "{saved}");
    assert!(!paths.toolchain_selections().starts_with(&f.root));
    drop(ide);
    let mut ide = f.ide();
    assert_eq!(ide.selected_toolchain(PROJECT), Some(venv.as_path()));

    // Forgetting it is saved too.
    ide.select_toolchain(PROJECT, None).unwrap();
    assert_eq!(ide.selected_toolchain(PROJECT), None);
    drop(ide);
    let ide = f.ide();
    assert_eq!(ide.selected_toolchain(PROJECT), None);
}

#[test]
fn a_broken_environment_is_shown_and_cannot_be_chosen() {
    let f = Fixture::new();
    // The base interpreter the environment was made from is gone.
    fs::remove_dir(f.dir.path().join("base-python")).unwrap();
    let mut ide = f.ide();
    let venv = venv_python(&f.root.join("py").join(".venv"));
    let candidates = ide.toolchain_candidates(PROJECT);
    let found = candidates.iter().find(|c| c.path == venv).unwrap();
    assert!(found.problem.is_some(), "{found:?}");
    let err = ide.select_toolchain(PROJECT, Some(&venv)).unwrap_err();
    assert!(err.contains("the environment is broken"), "{err}");
    assert_eq!(ide.selected_toolchain(PROJECT), None);
}

/// A language server's own runtime (Node for Pyright, the .NET runtime
/// for csharp-ls) comes from the toolchain service, never from `PATH`:
/// only the server's environment gets its folder and variables.
#[cfg(unix)]
#[test]
fn server_runtimes_are_resolved_by_the_toolchain_service() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let machine = dir.path().join("machine");
    let home = machine.join("home");
    let exe = |path: PathBuf| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    let node_bin = home.join(".nvm/versions/node/v22.4.0/bin");
    exe(node_bin.join("node"));
    let dotnet = home.join(".dotnet");
    exe(dotnet.join("dotnet"));
    fs::create_dir_all(dotnet.join("shared/Microsoft.NETCore.App/9.0.1")).unwrap();
    let empty = machine.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let mut env = std::collections::BTreeMap::new();
    env.insert("PATH".to_owned(), empty.to_string_lossy().into_owned());
    let mut host = ide_toolchains::Host::new(
        ide_toolchains::Os::current(),
        ide_toolchains::Arch::current(),
        Some(home.clone()),
        env,
    );
    host.system_root = Some(machine.clone());
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config")));
    options.toolchain_host = Some(host);
    let ide = Ide::new(options);

    let node = ide.server_runtime_environment(&["node".to_owned()]);
    let path = &node.iter().find(|(k, _)| k == "PATH").unwrap().1;
    let mut dirs = std::env::split_paths(path);
    assert_eq!(dirs.next().unwrap(), node_bin);
    assert!(node.iter().all(|(k, _)| k == "PATH"), "{node:?}");

    let runtime = ide.server_runtime_environment(&["dotnet-runtime".to_owned()]);
    let root = &runtime.iter().find(|(k, _)| k == "DOTNET_ROOT").unwrap().1;
    assert_eq!(Path::new(root), dotnet);

    // A runtime nobody has installed adds nothing; the server reports it.
    let mut options = IdeOptions::new(ConfigPaths::at(dir.path().join("config2")));
    let mut bare = ide_toolchains::Host::new(
        ide_toolchains::Os::current(),
        ide_toolchains::Arch::current(),
        Some(empty.clone()),
        Default::default(),
    );
    bare.system_root = Some(empty);
    options.toolchain_host = Some(bare);
    let ide = Ide::new(options);
    // Only the launch environment's PATH (unset here): no runtime ahead.
    for runtime in ["node", "no-such-tool"] {
        let env = ide.server_runtime_environment(&[runtime.to_owned()]);
        assert_eq!(env, vec![("PATH".to_owned(), String::new())], "{runtime}");
    }
    assert!(ide.server_runtime_environment(&[]).is_empty());
}

/// An interpreter chosen before the toolchain service (a `[[project]]`
/// entry) becomes the service's per-project choice once discovery lists
/// it, and the file is saved in the new form.
#[cfg(unix)]
#[test]
fn an_interpreter_chosen_before_the_service_migrates_to_a_tool_choice() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    let project = {
        let ide = f.ide();
        let ProjectsState::Ready(report) = ide.projects() else {
            unreachable!()
        };
        report
            .projects
            .iter()
            .find(|p| p.language.as_str() == "python")
            .unwrap()
            .id
            .clone()
    };
    let home = f.dir.path().join("home");
    let python = home.join(".pyenv/versions/3.12.4/bin/python3");
    fs::create_dir_all(python.parent().unwrap()).unwrap();
    fs::write(&python, "#!/bin/sh\necho Python 3.12.4\n").unwrap();
    fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
    let config = f.dir.path().join("config-legacy");
    fs::create_dir_all(&config).unwrap();
    let file = config.join("toolchains.toml");
    fs::write(
        &file,
        format!(
            "version = 1\n\n[[project]]\nworkspace = {:?}\nproject = {:?}\ntoolchain = {:?}\n",
            f.root.to_string_lossy(),
            project,
            python.to_string_lossy()
        ),
    )
    .unwrap();

    let mut env = std::collections::BTreeMap::new();
    env.insert("PATH".to_owned(), String::new());
    let mut host = ide_toolchains::Host::new(
        ide_toolchains::Os::current(),
        ide_toolchains::Arch::current(),
        Some(home.clone()),
        env,
    );
    host.system_root = Some(f.dir.path().join("no-system"));
    let mut options = IdeOptions::new(ConfigPaths::at(&config));
    options.toolchain_host = Some(host);
    let mut ide = Ide::new(options);
    ide.open_workspace(&f.root).unwrap();
    ide.request_projects().unwrap();
    ide.toolchains_activate_all();
    poll_until(&mut ide, "migration", |_| {
        fs::read_to_string(&file).is_ok_and(|t| t.contains("[[tool]]"))
    });
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("tool = \"python\""), "{text}");
    // The old entry stays for the provider that reads it.
    assert!(text.contains("[[project]]"), "{text}");

    // Both lists hold one choice from here on (P4-037), whichever page it
    // is made on.
    let saved = || fs::read_to_string(&file).unwrap();
    assert_eq!(ide.selected_toolchain(&project), Some(python.as_path()));
    ide.select_project_tool(&project, "python", None).unwrap();
    assert_eq!(ide.selected_toolchain(&project), None);
    assert!(!saved().contains("pyenv"), "{}", saved());
    ide.select_project_tool(&project, "python", Some(&python))
        .unwrap();
    assert_eq!(ide.selected_toolchain(&project), Some(python.as_path()));
    // An environment discovery does not list replaces it in both.
    let venv = venv_python(&f.root.join("py").join(".venv"));
    ide.select_toolchain(&project, Some(&venv)).unwrap();
    let text = saved();
    assert!(
        text.contains(".venv") && !text.contains("[[tool]]"),
        "{text}"
    );
}

/// Overrides set from the view: validated, kept in the user's
/// configuration (never settings.toml or the workspace), used before
/// discovery's own finds, and cleared again.
#[test]
fn overrides_from_the_view_are_validated_saved_and_used() {
    let f = Fixture::new();
    let mut ide = f.ide();
    let outside = f
        .dir
        .path()
        .join("tools")
        .join(if cfg!(windows) { "node.exe" } else { "node" });
    fs::create_dir_all(outside.parent().unwrap()).unwrap();
    fs::write(&outside, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&outside, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let err = ide
        .set_tool_override("no-such-tool", Some(&outside))
        .unwrap_err();
    assert!(err.contains("not a tool"), "{err}");
    let err = ide
        .set_tool_override("node", Some(Path::new("relative/node")))
        .unwrap_err();
    assert!(err.contains("absolute"), "{err}");
    let err = ide
        .set_tool_override("node", Some(&f.dir.path().join("missing")))
        .unwrap_err();
    assert!(err.contains("does not exist"), "{err}");

    // Inside a folder that may not run programs.
    let inside = f.root.join("py").join(".venv");
    ide.set_workspace_trust(false).unwrap();
    let err = ide.set_tool_override("python", Some(&inside)).unwrap_err();
    assert!(err.contains("may not run programs"), "{err}");
    ide.set_workspace_trust(true).unwrap();

    ide.set_tool_override("node", Some(&outside)).unwrap();
    assert!(
        ide.tool_overrides()
            .iter()
            .any(|(t, p, from_view)| t == "node" && *p == outside && *from_view)
    );
    let saved = fs::read_to_string(f.dir.path().join("config").join("toolchains.toml")).unwrap();
    assert!(saved.contains("[[override]]"), "{saved}");
    assert!(!f.dir.path().join("config").join("settings.toml").exists());
    poll_until(&mut ide, "discovery", |ide| !ide.toolchains_discovering());
    // (An empty file is no Windows executable; the lookup is checked on
    // Unix, where the file is made executable.)
    if cfg!(unix) {
        let env = ide.server_runtime_environment(&["node".to_owned()]);
        let path = &env.iter().find(|(k, _)| k == "PATH").unwrap().1;
        assert_eq!(
            std::env::split_paths(path).next().unwrap(),
            outside.parent().unwrap()
        );
    }

    ide.set_tool_override("node", None).unwrap();
    assert!(ide.tool_overrides().is_empty());
}

/// JDT LS on a Java older than it needs writes a warning where a protocol
/// message belongs. The failure names the Java it lacks, not only the
/// stray line (P4-037).
#[cfg(unix)]
#[test]
fn a_server_that_fails_without_its_runtime_says_which_one_it_needs() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let java = base.join("machine/home/.sdkman/candidates/java/21.0.2-tem");
    fs::create_dir_all(java.join("bin")).unwrap();
    fs::write(java.join("bin/java"), "#!/bin/sh\n").unwrap();
    fs::set_permissions(java.join("bin/java"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(java.join("release"), "JAVA_VERSION=\"21.0.2\"\n").unwrap();
    let ws = base.join("ws");
    write(&ws, "A.java", "class A {}\n");

    let mut host = ide_toolchains::Host::new(
        ide_toolchains::Os::current(),
        ide_toolchains::Arch::current(),
        Some(base.join("machine/home")),
        std::collections::BTreeMap::from([("PATH".to_owned(), String::new())]),
    );
    host.system_root = Some(base.join("machine/root"));
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.toolchain_host = Some(host);
    let stray = "WARNING: Using incubator modules: jdk.incubator.vector";
    options.server_overrides = vec![(
        LanguageId::new("java"),
        Some(ServerConfig::new("jdtls", "/bin/echo", &[stray]).needing(&["java>=25"])),
    )];
    let mut ide = Ide::new(options);
    ide.open_workspace(&ws).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.open_file(&ws.join("A.java")).unwrap();
    let failure = |ide: &Ide| {
        ide.service_statuses()
            .into_iter()
            .find_map(|s| match s.state {
                ServiceState::Failed { message } | ServiceState::Crashed { message } => {
                    Some(message)
                }
                _ => None,
            })
    };
    poll_until(&mut ide, "the failure", |ide| failure(ide).is_some());
    let message = failure(&ide).unwrap();
    assert!(
        message.contains(
            "jdtls needs java ≥ 25 to run, whatever the project uses, \
             and only 21.0.2 was found."
        ),
        "{message}"
    );
}
