//! Toolchain discovery in the core: lazy per ecosystem, started by
//! project discovery, refreshed by version files, never running a
//! workspace binary without execution permission, with user overrides
//! and the opt-in login-shell import. The machine is synthetic: a fake
//! home with a pyenv Python and a `PATH` with two folders.
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::tool_discovery::ShellImport;
use ide_core::{Ide, IdeOptions};
use ide_toolchains::{Arch, Choice, Host, Origin, Os, OverrideScope, Snapshot};

fn script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

struct Machine {
    dir: tempfile::TempDir,
    home: PathBuf,
    ws: PathBuf,
    system: PathBuf,
    marker: PathBuf,
}

impl Machine {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
        let home = base.join("home");
        let ws = base.join("ws");
        let system = base.join("system/bin");
        let marker = base.join("workspace-python-ran");
        script(
            &home.join(".pyenv/versions/3.12.1/bin/python3"),
            "echo Python 3.12.1",
        );
        script(&system.join("python3"), "echo Python 3.11.7");
        fs::create_dir_all(&ws).unwrap();
        fs::write(
            ws.join("pyproject.toml"),
            "[project]\nname = \"app\"\nversion = \"1.0\"\n",
        )
        .unwrap();
        script(
            &ws.join(".venv/bin/python3"),
            &format!("touch '{}'\necho Python 3.0.0", marker.display()),
        );
        Self {
            dir,
            home,
            ws,
            system,
            marker,
        }
    }

    fn ide(&self, settings: &str, extra_env: &[(&str, String)]) -> Ide {
        let config = self.dir.path().join("config");
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join("settings.toml"), settings).unwrap();
        let mut options = IdeOptions::new(ConfigPaths::at(&config));
        let mut env = std::collections::BTreeMap::from([(
            "PATH".to_owned(),
            format!(
                "{}:{}",
                self.ws.join(".venv/bin").display(),
                self.system.display()
            ),
        )]);
        env.extend(extra_env.iter().map(|(k, v)| ((*k).to_owned(), v.clone())));
        let mut host = Host::new(Os::current(), Arch::current(), Some(self.home.clone()), env);
        // This machine's own /usr/bin stays out of the synthetic one.
        host.system_root = Some(self.dir.path().join("system-root"));
        options.toolchain_host = Some(host);
        let mut ide = Ide::new(options);
        ide.open_workspace(&self.ws).unwrap();
        ide
    }
}

fn wait_for_snapshot(ide: &mut Ide, newer_than: Option<&Arc<Snapshot>>) -> Arc<Snapshot> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ide.poll(Instant::now());
        if let Some(s) = ide.toolchains()
            && newer_than.is_none_or(|old| !Arc::ptr_eq(old, &s))
            && !ide.toolchains_discovering()
        {
            return s;
        }
        assert!(Instant::now() < deadline, "no toolchain snapshot");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn discovery_is_lazy_and_starts_with_the_projects_ecosystem() {
    let m = Machine::new();
    let mut ide = m.ide("", &[]);
    for _ in 0..20 {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        ide.toolchains().is_none(),
        "nothing runs before an ecosystem is needed"
    );
    assert!(!ide.toolchains_discovering());

    ide.request_projects().unwrap();
    let snap = wait_for_snapshot(&mut ide, None);
    assert_eq!(ide.toolchains_active(), ["python"]);
    assert_eq!(
        snap.ecosystems,
        ["python"],
        "no other ecosystem was looked at"
    );

    let python = snap.of("python");
    let find = |p: &Path| python.iter().find(|i| i.executable.starts_with(p)).unwrap();
    let pyenv = find(&m.home);
    assert_eq!(pyenv.version.as_deref(), Some("3.12.1"));
    assert_eq!(pyenv.origin, Origin::VersionManager("pyenv".into()));
    let system = find(&m.system);
    assert_eq!(
        system.version.as_deref(),
        Some("3.11.7"),
        "read by running it"
    );
    let local = find(&m.ws);
    assert_eq!(local.version, None);
    assert!(
        local
            .version_note
            .as_deref()
            .unwrap()
            .contains("execution permission")
    );
    assert!(!m.marker.exists(), "the workspace's binary was not run");
    assert!(
        matches!(snap.choice("python"), Choice::One(i) if i.version.as_deref() == Some("3.12.1"))
    );

    // Trusting the folder allows reading the version by running it.
    ide.set_workspace_trust(true).unwrap();
    ide.toolchains_rediscover();
    let snap = wait_for_snapshot(&mut ide, Some(&snap));
    let local = snap
        .of("python")
        .iter()
        .find(|i| i.executable.starts_with(&m.ws))
        .unwrap()
        .clone();
    assert_eq!(local.version.as_deref(), Some("3.0.0"));
    assert!(m.marker.exists());
}

#[test]
fn a_version_file_change_rediscovers() {
    let m = Machine::new();
    let mut ide = m.ide("", &[]);
    ide.toolchains_activate_languages(&["python"]);
    let first = wait_for_snapshot(&mut ide, None);
    // Unrelated files do not.
    fs::write(m.ws.join("notes.txt"), "x").unwrap();
    let deadline = Instant::now() + Duration::from_millis(600);
    while Instant::now() < deadline {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(Arc::ptr_eq(&first, &ide.toolchains().unwrap()));
    fs::write(m.ws.join(".python-version"), "3.12\n").unwrap();
    let second = wait_for_snapshot(&mut ide, Some(&first));
    assert_eq!(second.of("python").len(), first.of("python").len());
}

#[test]
fn user_overrides_and_the_login_shell_path_are_used() {
    let m = Machine::new();
    let node = m.dir.path().join("custom-node");
    script(&node.join("bin/node"), "echo v22.1.0");
    let shell_node = m.dir.path().join("shell-only");
    script(&shell_node.join("node"), "echo v18.0.0");
    let shell = m.dir.path().join("fake-shell");
    script(
        &shell,
        &format!("printf 'PATH={}\\0HOME=/h\\0'", shell_node.display()),
    );
    let settings = format!(
        "[toolchains]\nimport_login_shell = true\n[[toolchains.override]]\ntool = \"node\"\npath = \"{}\"\n",
        node.display()
    );
    let mut ide = m.ide(&settings, &[("SHELL", shell.display().to_string())]);
    ide.toolchains_activate_languages(&["javascript"]);
    let snap = wait_for_snapshot(&mut ide, None);
    let nodes = snap.of("node");
    assert_eq!(nodes[0].origin, Origin::Override(OverrideScope::User));
    assert_eq!(nodes[0].executable, node.join("bin/node"));
    let from_shell = nodes
        .iter()
        .find(|i| i.executable == shell_node.join("node"))
        .expect("found through the login shell's PATH");
    assert_eq!(from_shell.origin, Origin::Path);
    match ide.shell_import() {
        ShellImport::Done {
            path, variables, ..
        } => {
            assert_eq!(path, &vec![shell_node.clone()]);
            assert_eq!(*variables, 2);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_login_shell_is_not_run_unless_turned_on() {
    let m = Machine::new();
    let ran = m.dir.path().join("shell-ran");
    let shell = m.dir.path().join("fake-shell");
    script(&shell, &format!("touch '{}'", ran.display()));
    let mut ide = m.ide("", &[("SHELL", shell.display().to_string())]);
    ide.toolchains_activate_languages(&["javascript"]);
    let snap = wait_for_snapshot(&mut ide, None);
    assert!(!ran.exists());
    assert_eq!(ide.shell_import(), &ShellImport::Off);
    // (System folders such as /usr are real here, so node may be found
    // there; never through a shell.)
    assert!(
        snap.of("node")
            .iter()
            .all(|i| i.origin != Origin::Path || !i.executable.starts_with(m.dir.path()))
    );
}

#[test]
fn folder_override_files_apply_only_where_programs_may_run() {
    let m = Machine::new();
    fs::create_dir_all(m.ws.join(".sorite")).unwrap();
    fs::write(
        m.ws.join(".sorite/toolchains.toml"),
        "[[override]]\ntool = \"python\"\npath = \".venv/bin/python3\"\n",
    )
    .unwrap();
    let mut ide = m.ide("", &[]);
    ide.toolchains_activate_languages(&["python"]);
    let snap = wait_for_snapshot(&mut ide, None);
    assert!(
        snap.of("python")
            .iter()
            .all(|i| !matches!(i.origin, Origin::Override(_))),
        "an untrusted folder's file is not applied"
    );
    let ignored = snap
        .diagnostics
        .iter()
        .find(|d| d.tool == "overrides")
        .expect("the ignored file is reported");
    assert!(ignored.detail.contains("may not run programs"));
    assert!(!m.marker.exists());

    ide.set_workspace_trust(true).unwrap();
    ide.toolchains_rediscover();
    let snap = wait_for_snapshot(&mut ide, Some(&snap));
    let first = &snap.of("python")[0];
    assert_eq!(first.origin, Origin::Override(OverrideScope::Workspace));
    assert_eq!(first.executable, m.ws.join(".venv/bin/python3"));
    assert!(snap.diagnostics.iter().all(|d| d.tool != "overrides"));

    // Editing the file rediscovers; a broken file is reported.
    fs::write(
        m.ws.join(".sorite/toolchains.toml"),
        "[[override]]\ntool = 1\n",
    )
    .unwrap();
    let broken = wait_for_snapshot(&mut ide, Some(&snap));
    assert!(broken.diagnostics.iter().any(|d| d.tool == "overrides"));
}

/// Regression (Windows process storms): rediscovery did not remember what
/// programs printed, so every run (each newly activated ecosystem, each
/// version file change) started every `--version` and registry query
/// again. Now an unchanged program is not run again; asking to rediscover
/// runs everything.
#[test]
fn rediscovery_reuses_version_reads_until_asked_to_refresh() {
    let m = Machine::new();
    let mut ide = m.ide("", &[]);
    ide.toolchains_activate_languages(&["python"]);
    let first = wait_for_snapshot(&mut ide, None);
    let (_, ran) = ide.toolchains_probe_counts();
    assert!(ran >= 1, "the system python was run once");

    let mut last = first;
    for _ in 0..3 {
        ide.toolchains_rediscover();
        last = wait_for_snapshot(&mut ide, Some(&last));
    }
    let (hits, again) = ide.toolchains_probe_counts();
    assert_eq!(again, ran, "no program was started again");
    assert!(hits >= 3, "answered from memory: {hits}");
    assert_eq!(
        last.of("python")
            .iter()
            .find(|i| i.executable.starts_with(&m.system))
            .and_then(|i| i.version.as_deref()),
        Some("3.11.7")
    );

    // A changed program is run again.
    script(&m.system.join("python3"), "echo Python 3.11.10");
    ide.toolchains_rediscover();
    last = wait_for_snapshot(&mut ide, Some(&last));
    assert_eq!(ide.toolchains_probe_counts().1, ran + 1);
    assert_eq!(
        last.of("python")
            .iter()
            .find(|i| i.executable.starts_with(&m.system))
            .and_then(|i| i.version.as_deref()),
        Some("3.11.10")
    );

    // Asking to rediscover runs every probe.
    ide.toolchains_refresh();
    wait_for_snapshot(&mut ide, Some(&last));
    assert_eq!(ide.toolchains_probe_counts().1, ran + 1 + ran);
}

/// An ecosystem activated after a snapshot arrived is not in that
/// snapshot: until its own run lands, tools for it come from the quick
/// discovery, never from the older snapshot (which would report the tool
/// missing and refuse a build started right after a project opened).
#[test]
fn a_newly_activated_ecosystem_is_not_read_from_an_older_snapshot() {
    let m = Machine::new();
    script(&m.system.join("node"), "echo v22.1.0");
    let mut ide = m.ide("", &[]);
    ide.toolchains_activate_languages(&["python"]);
    let snap = wait_for_snapshot(&mut ide, None);
    assert!(snap.of("node").is_empty());

    ide.toolchains_activate_languages(&["javascript"]);
    assert!(ide.toolchains_active().contains(&"javascript".to_owned()));
    let tools = ide.resolved_tools(&ide_core::languages::LanguageId::new("javascript"), None);
    assert_eq!(
        tools.all("node").first().map(|t| t.path.clone()),
        Some(m.system.join("node")),
        "found before the javascript run arrived"
    );
}

/// A service connection's program acts with a permission no folder can
/// give, so a trusted folder cannot supply it either: not by a program on
/// the launch path, not by its override file, and not by a link.
#[test]
fn a_folder_never_supplies_the_program_of_a_service() {
    let m = Machine::new();
    let elsewhere = m.dir.path().join("elsewhere/python3");
    script(&elsewhere, "echo Python 9.9.9");
    fs::create_dir_all(m.ws.join(".sorite")).unwrap();
    fs::write(
        m.ws.join(".sorite/toolchains.toml"),
        format!(
            "[[override]]\ntool = \"python\"\npath = \"{}\"\n",
            elsewhere.display()
        ),
    )
    .unwrap();
    // The system's program, reached through the folder first on the path.
    fs::remove_file(m.ws.join(".venv/bin/python3")).unwrap();
    std::os::unix::fs::symlink(m.system.join("python3"), m.ws.join(".venv/bin/python3")).unwrap();
    let mut ide = m.ide("", &[]);
    ide.set_workspace_trust(true).unwrap();
    ide.toolchains_activate_languages(&["python"]);
    let snapshot = wait_for_snapshot(&mut ide, None);
    assert_eq!(
        snapshot.of("python")[0].origin,
        Origin::Override(OverrideScope::Workspace),
        "the folder's own work does follow its file"
    );
    let used = ide.tool_outside_folders_for_test("python").unwrap();
    assert!(!used.starts_with(&m.ws), "{}", used.display());
    assert!(
        used.starts_with(&m.system) || used.starts_with(&m.home),
        "{}",
        used.display()
    );
}
