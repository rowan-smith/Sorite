//! Run and debug configurations (Phase 3 018): files, precedence,
//! editing, persistence across sessions, secrets and damaged files.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::credentials::{CredentialChoice, MemoryStore};
use ide_core::invalidations::Invalidation;
use ide_core::runconfig::{EnvEntry, RunConfiguration, RunKind, Scope, Severity};
use ide_core::{Ide, IdeOptions};

const SHARED: &str = r#"
version = 1

[[configuration]]
id = "api"
name = "API"
type = "custom"
program = "dotnet"
args = ["run"]
env = [{ name = "DB_PASSWORD", secret = "db" }]

[[configuration]]
id = "web"
name = "Frontend"
type = "custom"
program = "npm"
args = ["run", "dev"]

[[configuration]]
id = "both"
name = "Both"
type = "compound"
components = [
  { configuration = "api", ready = { output = "listening" } },
  { configuration = "web", after = ["api"] },
]
"#;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
    /// The credential store sessions of this fixture share (the
    /// operating system's store stands in for it across sessions).
    store: Arc<MemoryStore>,
}

fn fixture(shared: Option<&str>) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(root.join(".sorite")).unwrap();
    if let Some(text) = shared {
        fs::write(root.join(".sorite/run.toml"), text).unwrap();
    }
    Fixture {
        _dir: dir,
        root,
        config: base.join("config"),
        store: Arc::new(MemoryStore::default()),
    }
}

fn open(f: &Fixture) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.credentials = CredentialChoice::Store(f.store.clone());
    let mut ide = Ide::new(options);
    ide.open_workspace(&f.root).unwrap();
    ide.open_credentials();
    wait_until(&mut ide, "credentials", |ide| {
        ide.credential_status().loaded
    });
    ide
}

fn ids(ide: &Ide) -> Vec<String> {
    ide.run_configurations()
        .iter()
        .map(|e| e.config.id.clone())
        .collect()
}

fn custom(id: &str, program: &str) -> RunConfiguration {
    let mut config = RunConfiguration::new(id, id.to_uppercase(), RunKind::Custom);
    config.program = Some(program.into());
    config
}

#[test]
fn shared_and_private_configurations_combine_and_persist_across_sessions() {
    let f = fixture(Some(SHARED));
    let mut ide = open(&f);
    assert_eq!(ids(&ide), ["api", "web", "both"]);
    // The API needs a secret this computer does not have yet.
    let api = ide.run_configuration("api").unwrap();
    assert!(!api.runnable());
    assert!(api.issues.iter().any(|i| i.message.contains("`db`")));
    ide.take_invalidations();
    ide.set_run_secret("db", Some("hunter2".into())).unwrap();
    assert!(
        ide.take_invalidations()
            .contains(&Invalidation::RunConfigurations)
    );
    assert!(ide.run_configuration("api").unwrap().runnable());

    // A private override of `web`, a private configuration, a favourite,
    // an order and a selection.
    let mut web = custom("web", "pnpm");
    web.name = "Frontend (pnpm)".into();
    ide.save_run_configuration(web, Scope::Private, None)
        .unwrap();
    ide.save_run_configuration(custom("scratch", "make"), Scope::Private, None)
        .unwrap();
    ide.set_run_favourite("both", true).unwrap();
    ide.move_run_configuration("scratch", 0).unwrap();
    ide.select_run_configuration("both").unwrap();
    let web = ide.run_configuration("web").unwrap();
    assert_eq!((web.scope, web.overrides_shared), (Scope::Private, true));

    // A new session reads everything back.
    drop(ide);
    let mut again = open(&f);
    assert_eq!(ids(&again), ["scratch", "both", "api", "web"]);
    assert_eq!(
        again.selected_run_configuration().unwrap().config.id,
        "both"
    );
    assert_eq!(
        again.run_configuration("web").unwrap().config.name,
        "Frontend (pnpm)"
    );
    assert!(
        again.run_configuration("api").unwrap().runnable(),
        "secret kept"
    );
    assert_eq!(again.run_secret_names(), ["db"]);

    // Deleting the private override shows the shared one again.
    again
        .delete_run_configuration("web", Scope::Private)
        .unwrap();
    let web = again.run_configuration("web").unwrap();
    assert_eq!(
        (web.scope, web.config.name.as_str()),
        (Scope::Shared, "Frontend")
    );

    // The secret value is only in the credential store: not in either
    // configuration file nor the names file.
    let shared = fs::read_to_string(f.root.join(".sorite/run.toml")).unwrap();
    let private = fs::read_to_string(f.config.join("run-configurations.toml")).unwrap();
    let names = fs::read_to_string(f.config.join("credentials.toml")).unwrap();
    assert!(!shared.contains("hunter2") && !private.contains("hunter2"));
    assert!(
        names.contains("run/db") && !names.contains("hunter2"),
        "{names}"
    );
    assert!(!f.config.join("run-secrets.toml").exists());
}

#[test]
fn shared_edits_rename_duplicate_and_delete_keep_references() {
    let f = fixture(Some(SHARED));
    let mut ide = open(&f);
    ide.select_run_configuration("api").unwrap();
    // Rename `api` to `backend`: the compound and the selection follow.
    let mut renamed = ide.run_configuration("api").unwrap().config.clone();
    renamed.id = "backend".into();
    ide.save_run_configuration(renamed, Scope::Shared, Some("api"))
        .unwrap();
    assert_eq!(ids(&ide), ["backend", "web", "both"]);
    let both = &ide.run_configuration("both").unwrap().config;
    assert_eq!(both.components[0].configuration, "backend");
    assert_eq!(both.components[1].after, ["backend"]);
    assert_eq!(
        ide.selected_run_configuration().unwrap().config.id,
        "backend"
    );

    // A duplicate gets a free id in the same file.
    let copy = ide.duplicate_run_configuration("web").unwrap();
    assert_eq!(copy, "web-2");
    assert_eq!(ide.run_configuration(&copy).unwrap().scope, Scope::Shared);
    // An id in use is refused.
    let err = ide
        .save_run_configuration(custom("web", "x"), Scope::Shared, Some("web-2"))
        .unwrap_err();
    assert!(err[0].message.contains("already used"));

    ide.delete_run_configuration("web-2", Scope::Shared)
        .unwrap();
    let text = fs::read_to_string(f.root.join(".sorite/run.toml")).unwrap();
    assert!(text.starts_with("version = 1"));
    assert!(text.contains("backend") && !text.contains("web-2"));
}

#[test]
fn invalid_configurations_are_refused_at_the_edit_boundary() {
    let f = fixture(None);
    let mut ide = open(&f);
    let mut bad = custom("x", "tool");
    bad.cwd = Some("../outside".into());
    bad.toolchain = Some("/usr/bin/dotnet".into());
    let err = ide
        .save_run_configuration(bad, Scope::Shared, None)
        .unwrap_err();
    assert!(err.len() >= 2, "{err:?}");
    // A secret-looking plain value saves, with a warning.
    let mut warned = custom("y", "tool");
    warned.env.push(EnvEntry::text("API_TOKEN", "abc"));
    let issues = ide
        .save_run_configuration(warned, Scope::Shared, None)
        .unwrap();
    assert!(issues.iter().any(|i| i.severity == Severity::Warning));
    assert_eq!(ids(&ide), ["y"], "only the valid one was saved");
}

#[test]
fn damaged_and_newer_files_are_reported_and_never_overwritten() {
    let f = fixture(Some(
        "version = 7\n[[configuration]]\nid = \"a\"\nname = \"A\"\ntype = \"custom\"\nprogram = \"x\"\n",
    ));
    fs::create_dir_all(&f.config).unwrap();
    fs::write(
        f.config.join("run-configurations.toml"),
        "this is = = not toml",
    )
    .unwrap();
    let mut ide = open(&f);
    assert_eq!(ids(&ide), ["a"], "a newer file still loads");
    let issues = ide.run_configuration_file_issues();
    assert!(
        issues
            .iter()
            .any(|(p, i)| p.ends_with("run.toml") && i.message.contains("newer"))
    );
    assert!(
        issues
            .iter()
            .any(|(p, _)| p.ends_with("run-configurations.toml"))
    );
    assert!(
        ide.save_run_configuration(custom("b", "y"), Scope::Shared, None)
            .is_err()
    );
    assert!(
        ide.select_run_configuration("a").is_err(),
        "private file left alone"
    );
    assert_eq!(
        fs::read_to_string(f.config.join("run-configurations.toml")).unwrap(),
        "this is = = not toml"
    );
}

#[test]
fn an_edit_on_disk_is_picked_up_and_imports_rename_clashes() {
    let f = fixture(Some(SHARED));
    let mut ide = open(&f);
    let path = f.root.join(".sorite/run.toml");
    // Once the folder is watched (natively or by polling).
    let dir = f.root.join(".sorite");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        ide.poll(Instant::now());
        let (native, polled) = ide.watch_subscriptions();
        if native.contains(&dir) || polled.contains(&dir) {
            break;
        }
        assert!(Instant::now() < deadline, "{native:?} {polled:?}");
        ide.wait_for_background(Duration::from_millis(20));
    }
    fs::write(
        &path,
        format!("{SHARED}\n[[configuration]]\nid = \"lint\"\nname = \"Lint\"\ntype = \"custom\"\nprogram = \"cargo\"\n"),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while ide.run_configuration("lint").is_none() {
        assert!(Instant::now() < deadline, "the change was not picked up");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }

    let (imported, _) = ide
        .import_run_configurations(
            "[[configuration]]\nid = \"web\"\nname = \"Other web\"\ntype = \"custom\"\nprogram = \"vite\"\n",
            Scope::Private,
        )
        .unwrap();
    assert_eq!(imported, ["web-2"]);
    assert!(
        ide.import_run_configurations("nonsense [", Scope::Private)
            .is_err()
    );
}

#[test]
fn a_link_is_neither_read_nor_written() {
    #[cfg(unix)]
    {
        let f = fixture(None);
        let outside = f.root.parent().unwrap().join("outside.toml");
        fs::write(&outside, SHARED).unwrap();
        std::os::unix::fs::symlink(&outside, f.root.join(".sorite/run.toml")).unwrap();
        let mut ide = open(&f);
        assert!(ids(&ide).is_empty());
        assert!(
            ide.run_configuration_file_issues()
                .iter()
                .any(|(_, i)| i.message.contains("link"))
        );
        assert!(
            ide.save_run_configuration(custom("z", "x"), Scope::Shared, None)
                .is_err()
        );
        assert_eq!(fs::read_to_string(&outside).unwrap(), SHARED);
    }
}

// ---- running ------------------------------------------------------------------

use ide_core::run_sessions::{ComponentState, RunMode, RunSessionId};
use ide_core::runconfig::{Component, Readiness};

fn fake_proc() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-proc{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-process", "--bin", "ide-fake-proc"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

/// A private configuration running the fake process with `args`.
fn fake(id: &str, args: &[&str]) -> RunConfiguration {
    let mut config = custom(id, &fake_proc().to_string_lossy());
    config.args = args.iter().map(|a| a.to_string()).collect();
    config
}

fn states(ide: &Ide, id: &RunSessionId) -> Vec<ComponentState> {
    ide.run_session(id)
        .unwrap()
        .components
        .iter()
        .map(|c| c.state.clone())
        .collect()
}

fn wait_until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

fn trusted(f: &Fixture) -> Ide {
    let mut ide = open(f);
    ide.set_workspace_trust(true).unwrap();
    ide
}

#[test]
fn a_configuration_runs_through_the_task_lifecycle_with_its_secret_masked_in_the_preview() {
    let f = fixture(None);
    let mut ide = trusted(&f);
    let mut config = fake("env", &["getenv", "DB_PASSWORD", "MODE"]);
    config.env = vec![
        EnvEntry::secret("DB_PASSWORD", "db"),
        EnvEntry::text("MODE", "dev"),
    ];
    ide.save_run_configuration(config, Scope::Private, None)
        .unwrap();
    assert!(
        ide.start_run_configuration("env", RunMode::Run)
            .unwrap_err()
            .contains("`db`"),
        "a missing secret refuses at the start"
    );
    ide.set_run_secret("db", Some("hunter2".into())).unwrap();

    let preview = ide.run_configuration_preview("env", RunMode::Run).unwrap();
    let env = &preview.components[0].env;
    assert!(env.contains(&("DB_PASSWORD".into(), "••••••".into())));
    assert!(env.contains(&("MODE".into(), "dev".into())));
    assert!(!format!("{preview:?}").contains("hunter2"));

    // Debug does not apply to a custom command.
    let err = ide
        .start_run_configuration("env", RunMode::Debug)
        .unwrap_err();
    assert!(err.contains("cannot be debugged"), "{err}");

    let session = ide.start_run_configuration("env", RunMode::Run).unwrap();
    wait_until(&mut ide, "exit", |ide| {
        ide.run_session(&session).unwrap().is_finished()
    });
    assert_eq!(states(&ide, &session), [ComponentState::Exited]);
    let run = ide.run_session(&session).unwrap().components[0].runs[0];
    let out = ide
        .task_output(run, ide_core::languages::provider::OutputStream::Stdout)
        .unwrap();
    assert!(out.contains("MODE=dev"), "{out}");
    assert!(out.contains("DB_PASSWORD="), "{out}");
    assert!(
        !out.contains("hunter2"),
        "the secret is masked in kept output: {out}"
    );
}

#[test]
fn untrusted_folders_and_unresolvable_toolchains_refuse_before_anything_starts() {
    let f = fixture(None);
    let mut ide = open(&f);
    ide.save_run_configuration(fake("a", &["exit", "0"]), Scope::Private, None)
        .unwrap();
    assert!(
        ide.start_run_configuration("a", RunMode::Run).is_err(),
        "untrusted"
    );
    assert!(ide.task_runs().is_empty());
    assert!(ide.run_selection().unwrap().run_disabled.is_some());

    ide.set_workspace_trust(true).unwrap();
    let mut pinned = fake("b", &["exit", "0"]);
    pinned.toolchain = Some("node>=999".into());
    ide.save_run_configuration(pinned, Scope::Private, None)
        .unwrap();
    let err = ide.start_run_configuration("b", RunMode::Run).unwrap_err();
    assert!(err.contains("node>=999"), "{err}");
    assert!(ide.task_runs().is_empty());
    let preview = ide.run_configuration_preview("b", RunMode::Run).unwrap();
    assert!(!preview.components[0].notes.is_empty());
}

#[test]
fn a_compound_starts_in_order_waits_for_readiness_and_stops_only_its_own_runs() {
    let f = fixture(None);
    let mut ide = trusted(&f);
    let api = fake(
        "api",
        &[
            "script",
            "out:starting",
            "sleep:300",
            "out:Now listening",
            "sleep:60000",
        ],
    );
    let web = fake("web", &["sleep"]);
    let mut both = RunConfiguration::new("both", "Both", RunKind::Compound);
    both.components = vec![
        Component {
            configuration: "api".into(),
            after: Vec::new(),
            ready: Readiness::Output("Now listening".into()),
            timeout: None,
        },
        Component {
            configuration: "web".into(),
            after: vec!["api".into()],
            ready: Readiness::Started,
            timeout: None,
        },
    ];
    for c in [api, web, both] {
        ide.save_run_configuration(c, Scope::Private, None).unwrap();
    }
    // An unrelated task the session must not touch.
    ide.save_run_configuration(fake("other", &["sleep"]), Scope::Private, None)
        .unwrap();
    let other = ide.start_run_configuration("other", RunMode::Run).unwrap();

    let session = ide.start_run_configuration("both", RunMode::Run).unwrap();
    assert_eq!(
        states(&ide, &session)[1],
        ComponentState::Waiting,
        "the frontend waits for the API"
    );
    wait_until(&mut ide, "the API to be ready", |ide| {
        states(ide, &session)[0] == ComponentState::Ready
    });
    wait_until(&mut ide, "the frontend to start", |ide| {
        states(ide, &session)[1] == ComponentState::Ready
    });

    ide.stop_run_session(&session).unwrap();
    wait_until(&mut ide, "the runs to stop", |ide| {
        ide.run_session(&session)
            .unwrap()
            .components
            .iter()
            .flat_map(|c| &c.runs)
            .all(|r| ide.task_run(*r).is_some_and(|v| v.state.is_finished()))
    });
    assert_eq!(
        states(&ide, &session),
        [ComponentState::Cancelled, ComponentState::Cancelled]
    );
    let other_run = ide.run_session(&other).unwrap().components[0].runs[0];
    assert!(
        ide.task_run(other_run).unwrap().state.is_active(),
        "a run the session does not own keeps running"
    );

    // Rerun starts the compound again as a new session.
    let again = ide.rerun_session(&session).unwrap();
    assert_ne!(again, session);
    ide.stop_run_session(&again).unwrap();
    ide.stop_run_session(&other).unwrap();
}

#[test]
fn a_failing_component_shows_partial_failure_and_cancels_what_waits_for_it() {
    let f = fixture(None);
    let mut ide = trusted(&f);
    let mut both = RunConfiguration::new("both", "Both", RunKind::Compound);
    both.components = vec![
        Component {
            configuration: "migrate".into(),
            after: Vec::new(),
            ready: Readiness::Exited,
            timeout: None,
        },
        Component {
            configuration: "api".into(),
            after: vec!["migrate".into()],
            ready: Readiness::Started,
            timeout: None,
        },
        Component {
            configuration: "docs".into(),
            after: Vec::new(),
            ready: Readiness::Started,
            timeout: None,
        },
    ];
    for c in [
        fake("migrate", &["exit", "3"]),
        fake("api", &["sleep"]),
        fake("docs", &["script", "sleep:200", "exit:0"]),
        both,
    ] {
        ide.save_run_configuration(c, Scope::Private, None).unwrap();
    }
    let session = ide.start_run_configuration("both", RunMode::Run).unwrap();
    wait_until(&mut ide, "the session to finish", |ide| {
        ide.run_session(&session).unwrap().is_finished()
    });
    let states = states(&ide, &session);
    assert!(
        matches!(&states[0], ComponentState::Failed(why) if why.contains("exit code 3")),
        "{states:?}"
    );
    assert_eq!(states[1], ComponentState::Cancelled, "never started");
    assert_eq!(
        states[2],
        ComponentState::Exited,
        "independent components finish"
    );
    assert!(
        ide.run_session(&session).unwrap().components[1]
            .runs
            .is_empty()
    );
    let summary = ide.run_session(&session).unwrap().summary();
    assert!(summary.contains("1 failed"), "{summary}");
}

#[test]
fn steps_before_run_in_order_and_a_failing_step_stops_the_start() {
    let f = fixture(None);
    let mut ide = trusted(&f);
    let mut main = fake("main", &["exit", "0"]);
    main.before = vec!["prep".into(), "check".into()];
    for c in [
        fake("prep", &["exit", "0"]),
        fake("check", &["exit", "1"]),
        main,
    ] {
        ide.save_run_configuration(c, Scope::Private, None).unwrap();
    }
    let session = ide.start_run_configuration("main", RunMode::Run).unwrap();
    wait_until(&mut ide, "the session to finish", |ide| {
        ide.run_session(&session).unwrap().is_finished()
    });
    let component = &ide.run_session(&session).unwrap().components[0];
    assert_eq!(component.runs.len(), 2, "prep and check ran; main did not");
    assert!(matches!(&component.state, ComponentState::Failed(why) if why.starts_with("check")));
}

#[test]
fn toolbar_commands_match_the_methods_and_agents_cannot_run_them() {
    use ide_core::commands::ids;
    let f = fixture(None);
    let mut ide = open(&f);
    // Nothing configured: Run says why.
    assert!(ide.run_selection().is_none());
    let err = ide.execute_command(ids::RUN_SELECTED, None).unwrap_err();
    assert!(
        err.contains("restricted") || err.contains("no run configuration"),
        "{err}"
    );
    ide.save_run_configuration(fake("serve", &["sleep"]), Scope::Private, None)
        .unwrap();
    ide.save_run_configuration(fake("once", &["exit", "0"]), Scope::Private, None)
        .unwrap();
    ide.select_run_configuration("serve").unwrap();
    // Restricted: the command is refused like the method.
    let err = ide.execute_command(ids::RUN_SELECTED, None).unwrap_err();
    assert!(err.contains("restricted"), "{err}");
    let selection = ide.run_selection().unwrap();
    assert!(selection.run_disabled.is_some());
    assert!(
        selection
            .debug_disabled
            .unwrap()
            .contains("cannot be debugged")
    );

    ide.set_workspace_trust(true).unwrap();
    assert_eq!(ide.run_selection().unwrap().run_disabled, None);
    ide.execute_command(ids::RUN_SELECTED, None).unwrap();
    assert_eq!(ide.run_sessions().len(), 1);
    assert_eq!(ide.run_status().unwrap(), "SERVE · 1 running");
    // Rerun replaces the running session with a new one.
    ide.execute_command(ids::RUN_RERUN, None).unwrap();
    assert_eq!(ide.run_sessions().len(), 2);
    assert!(ide.run_sessions()[0].components[0].state == ComponentState::Cancelled);
    ide.execute_command(ids::RUN_STOP, None).unwrap();
    assert!(ide.run_sessions().iter().all(|s| s.is_finished()));
    assert!(
        ide.execute_command(ids::RUN_STOP, None)
            .unwrap_err()
            .contains("nothing is running")
    );

    // An agent reaches none of them.
    use ide_core::access::{CallContext, Caller, CancelToken, Deadline};
    let agent = CallContext::new(
        Caller::Agent {
            run: 1,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    );
    for id in [
        ids::RUN_SELECTED,
        ids::DEBUG_SELECTED,
        ids::RUN_RERUN,
        ids::RUN_STOP,
    ] {
        assert!(ide.execute_command_as(&agent, id, None).is_err(), "{id}");
    }
    assert_eq!(ide.run_sessions().len(), 2, "nothing started");
}

#[test]
fn a_custom_command_runs_in_its_own_folder_of_a_multi_root_workspace() {
    let f = fixture(None);
    let mut ide = trusted(&f);
    // A second folder, trusted, with its own shared file.
    let second = f.root.parent().unwrap().join("tools");
    fs::create_dir_all(second.join(".sorite")).unwrap();
    // A shared program is a name on PATH or a path inside its folder.
    let exe = format!("bin/fake{}", std::env::consts::EXE_SUFFIX);
    fs::create_dir_all(second.join("bin")).unwrap();
    fs::copy(fake_proc(), second.join(&exe)).unwrap();
    let program = toml::Value::String(exe);
    fs::write(
        second.join(".sorite/run.toml"),
        format!(
            "version = 1\n[[configuration]]\nid = \"lint\"\nname = \"Lint\"\ntype = \"custom\"\nprogram = {program}\nargs = [\"args\"]\n"
        ),
    )
    .unwrap();
    ide.add_roots(vec![second.clone()]).unwrap();
    wait_until(&mut ide, "the second folder", |ide| {
        !ide.roots_pending() && ide.run_configuration("lint").is_some()
    });
    let id = ide
        .roots()
        .iter()
        .find(|r| r.root() == second)
        .unwrap()
        .id();
    ide.set_root_permission(id, ide_core::trust::Permission::WorkspaceExecution, true)
        .unwrap();
    // Its own file's folder, and the folder a private one names by label.
    let label = ide
        .roots()
        .iter()
        .find(|r| r.root() == second)
        .unwrap()
        .label()
        .to_owned();
    let mut named = fake("named", &["args"]);
    named.root = Some(label);
    ide.save_run_configuration(named, Scope::Private, None)
        .unwrap();
    for config in ["lint", "named"] {
        let session = ide.start_run_configuration(config, RunMode::Run).unwrap();
        wait_until(&mut ide, "the run", |ide| {
            ide.run_session(&session).unwrap().is_finished()
        });
        let run = ide.run_session(&session).unwrap().components[0].runs[0];
        let out = ide
            .task_output(run, ide_core::languages::provider::OutputStream::Stdout)
            .unwrap();
        assert!(
            out.lines().next() == Some(&format!("cwd:{}", second.display())),
            "{config}: {out}"
        );
    }
}

#[test]
fn a_component_that_never_becomes_ready_fails_after_its_timeout_and_is_stopped() {
    let f = fixture(None);
    let mut ide = trusted(&f);
    let mut both = RunConfiguration::new("both", "Both", RunKind::Compound);
    both.components = vec![
        Component {
            configuration: "api".into(),
            after: Vec::new(),
            ready: Readiness::Output("Now listening".into()),
            timeout: Some(1),
        },
        Component {
            configuration: "web".into(),
            after: vec!["api".into()],
            ready: Readiness::Started,
            timeout: None,
        },
    ];
    for c in [fake("api", &["sleep"]), fake("web", &["sleep"]), both] {
        ide.save_run_configuration(c, Scope::Private, None).unwrap();
    }
    let preview = ide.run_configuration_preview("both", RunMode::Run).unwrap();
    assert_eq!(
        preview.components[0].ready_within,
        Some(Duration::from_secs(1))
    );
    assert_eq!(
        preview.components[1].ready_within, None,
        "started needs no wait"
    );
    let session = ide.start_run_configuration("both", RunMode::Run).unwrap();
    wait_until(&mut ide, "the timeout", |ide| {
        ide.run_session(&session).unwrap().is_finished()
    });
    let states = states(&ide, &session);
    assert!(
        matches!(&states[0], ComponentState::Failed(why) if why.contains("not ready within 1 s")),
        "{states:?}"
    );
    assert_eq!(states[1], ComponentState::Cancelled);
    let run = ide.run_session(&session).unwrap().components[0].runs[0];
    wait_until(&mut ide, "the API to be stopped", |ide| {
        ide.task_run(run).is_some_and(|v| v.state.is_finished())
    });

    // Out-of-range timeouts are refused at the edit boundary.
    let mut bad = ide.run_configuration("both").unwrap().config.clone();
    bad.components[0].timeout = Some(0);
    assert!(
        ide.save_run_configuration(bad, Scope::Private, Some("both"))
            .is_err()
    );
}

#[test]
fn an_old_secrets_file_moves_into_the_credential_store_once() {
    let f = fixture(Some(SHARED));
    fs::create_dir_all(&f.config).unwrap();
    let legacy = ConfigPaths::at(&f.config).run_secrets();
    fs::write(&legacy, "[secret]\ndb = \"hunter22\"\napi = \"k3y\"\n").unwrap();
    let mut ide = open(&f);
    assert!(!legacy.exists(), "deleted once every value is stored");
    assert_eq!(ide.run_secret_names(), ["api", "db"]);
    assert!(ide.run_configuration("api").unwrap().runnable());
    assert_eq!(ide.credential_status().problem, None);
    // The values are in the store under this profile, not in any file.
    let names = fs::read_to_string(f.config.join("credentials.toml")).unwrap();
    assert!(!names.contains("hunter22"), "{names}");
    ide.set_run_secret("db", None).unwrap();
    assert_eq!(ide.run_secret_names(), ["api"]);
    assert!(!ide.run_configuration("api").unwrap().runnable());
    drop(ide);
    let ide = open(&f);
    assert_eq!(ide.run_secret_names(), ["api"], "the removal was kept");
}

#[test]
fn a_session_of_several_steps_shows_them_on_its_notification() {
    use ide_core::notifications::StepState;
    let f = fixture(None);
    let mut ide = trusted(&f);
    let mut main = fake("main", &["exit", "0"]);
    main.before = vec!["prep".into(), "check".into()];
    for c in [
        fake("prep", &["exit", "0"]),
        fake("check", &["exit", "1"]),
        main,
        fake("solo", &["exit", "0"]),
    ] {
        ide.save_run_configuration(c, Scope::Private, None).unwrap();
    }
    type Plan = (String, Vec<(String, StepState)>, bool);
    let plans = |ide: &Ide| -> Vec<Plan> {
        let page = ide.notifications_since(0);
        page.changed
            .iter()
            .filter(|n| n.source == ide_core::notifications::NotificationSource::Subsystem("run"))
            .map(|n| {
                (
                    n.title.clone(),
                    n.progress
                        .as_ref()
                        .map(|p| p.steps.iter().map(|s| (s.title.clone(), s.state)).collect())
                        .unwrap_or_default(),
                    n.finished,
                )
            })
            .collect()
    };
    let session = ide.start_run_configuration("main", RunMode::Run).unwrap();
    let started = plans(&ide);
    assert_eq!(started.len(), 1, "{started:?}");
    assert_eq!(started[0].0, "Run MAIN");
    assert_eq!(
        started[0].1,
        [
            ("PREP".to_owned(), StepState::Running),
            ("CHECK".to_owned(), StepState::Pending),
            ("Start MAIN".to_owned(), StepState::Pending),
        ]
    );
    wait_until(&mut ide, "the session to finish", |ide| {
        ide.run_session(&session).unwrap().is_finished()
    });
    // Finished: the steps went with the progress; the outcome stays.
    let done = plans(&ide);
    assert_eq!(done.len(), 1);
    assert!(done[0].2, "finished");
    let n = ide
        .notifications_since(0)
        .changed
        .into_iter()
        .find(|n| n.title == "Run MAIN")
        .unwrap();
    assert_eq!(n.level, ide_core::notifications::NotificationLevel::Error);
    assert!(n.text.contains("MAIN: check"), "{}", n.text);
    // A session of one step gets no plan of its own.
    let solo = ide.start_run_configuration("solo", RunMode::Run).unwrap();
    assert!(plans(&ide).iter().all(|p| p.0 != "Run SOLO"));
    wait_until(&mut ide, "solo to finish", |ide| {
        ide.run_session(&solo).unwrap().is_finished()
    });
}

// ---- the terminal and the page (P4-037) ---------------------------------------

use ide_core::runconfig::Console;

fn screen(ide: &Ide, terminal: ide_core::terminals::TerminalId) -> String {
    ide.terminal(terminal)
        .map(|t| t.snapshot().rows.join("\n"))
        .unwrap_or_default()
}

fn terminal_of(ide: &Ide, id: &RunSessionId) -> Option<ide_core::terminals::TerminalId> {
    let run = *ide.run_session(id)?.components[0].runs.last()?;
    ide.task_run(run)?.terminal
}

#[test]
fn a_program_that_reads_input_runs_in_a_terminal() {
    let f = fixture(None);
    let mut ide = trusted(&f);
    let mut config = fake(
        "ask",
        &["script", "out:name?", "line:", "env:WHO", "exit:3"],
    );
    config.console = Console::Terminal;
    config.env = vec![ide_core::runconfig::EnvEntry::text("WHO", "me")];
    ide.save_run_configuration(config, Scope::Private, None)
        .unwrap();
    let session = ide.start_run_configuration("ask", RunMode::Run).unwrap();
    wait_until(&mut ide, "the question", |ide| {
        terminal_of(ide, &session).is_some_and(|t| screen(ide, t).contains("name?"))
    });
    let terminal = terminal_of(&ide, &session).unwrap();
    // The window shows it by itself, once.
    assert_eq!(ide.take_opened_terminal(), Some(terminal));
    assert_eq!(ide.take_opened_terminal(), None);
    assert_eq!(states(&ide, &session), [ComponentState::Ready]);

    ide.terminal(terminal).unwrap().write(b"Ada\r").unwrap();
    wait_until(&mut ide, "the end", |ide| {
        ide.run_session(&session).unwrap().is_finished()
    });
    assert_eq!(
        states(&ide, &session),
        [ComponentState::Failed("exit code 3".into())]
    );
    // What it wrote stays to be read, in the terminal only. The end of the
    // program and its last output come on two threads, and Windows' own
    // console passes the output on after the program is gone.
    wait_until(&mut ide, "its last line", |ide| {
        screen(ide, terminal).contains("WHO=")
    });
    let text = screen(&ide, terminal);
    assert!(
        text.contains("line [Ada]") && text.contains("WHO=me"),
        "{text}"
    );
    let run = ide.run_session(&session).unwrap().components[0].runs[0];
    let out = ide
        .task_output(run, ide_core::languages::provider::OutputStream::Stdout)
        .unwrap();
    assert_eq!(out, "");
}

#[test]
fn stopping_closing_and_revoking_end_a_run_in_a_terminal() {
    let f = fixture(None);
    let mut ide = trusted(&f);
    let mut config = fake("wait", &["script", "out:up", "sleep:60000"]);
    config.console = Console::Terminal;
    ide.save_run_configuration(config, Scope::Private, None)
        .unwrap();
    for how in ["stop", "close", "revoke"] {
        let session = ide.start_run_configuration("wait", RunMode::Run).unwrap();
        wait_until(&mut ide, "the program", |ide| {
            terminal_of(ide, &session).is_some_and(|t| screen(ide, t).contains("up"))
        });
        let terminal = terminal_of(&ide, &session).unwrap();
        let run = ide.run_session(&session).unwrap().components[0].runs[0];
        match how {
            "stop" => ide.stop_run_session(&session).unwrap(),
            "close" => ide.close_terminal(terminal),
            _ => ide.set_workspace_trust(false).unwrap(),
        }
        wait_until(&mut ide, how, |ide| {
            ide.task_run(run).unwrap().state.is_finished()
        });
        // A stopped program's terminal stays to be read.
        assert_eq!(ide.terminal(terminal).is_some(), how == "stop", "{how}");
        if how == "stop" {
            assert!(ide.terminal(terminal).unwrap().exit().is_some());
            ide.close_terminal(terminal);
        }
    }
    assert!(ide.start_run_configuration("wait", RunMode::Run).is_err());
}

#[test]
fn a_terminal_cannot_be_ready_by_output_sorite_does_not_read() {
    let f = fixture(None);
    let mut ide = trusted(&f);
    let mut config = fake("up", &["script", "out:up"]);
    config.console = Console::Terminal;
    ide.save_run_configuration(config, Scope::Private, None)
        .unwrap();
    let mut both = RunConfiguration::new("both", "Both", RunKind::Compound);
    both.components = vec![Component {
        configuration: "up".into(),
        after: Vec::new(),
        ready: Readiness::Output("up".into()),
        timeout: None,
    }];
    ide.save_run_configuration(both, Scope::Private, None)
        .unwrap();
    let err = ide
        .start_run_configuration("both", RunMode::Run)
        .unwrap_err();
    assert!(err.contains("does not read"), "{err}");
}

#[test]
fn a_page_opens_once_the_program_listens_and_only_while_it_runs() {
    let f = fixture(None);
    let mut ide = trusted(&f);
    // Nothing listens at `port`. A program that another test starts holds a
    // copy of this test's listener until it runs, so a port can answer for
    // a moment after its listener was dropped here.
    let quiet = |port: u16| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            assert!(Instant::now() < deadline, "{port} still answers");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    quiet(port);
    let page = format!("http://127.0.0.1:{port}/shop");
    let mut config = fake("site", &["script", "sleep:60000"]);
    config.browser = Some(page.clone());
    ide.save_run_configuration(config, Scope::Private, None)
        .unwrap();

    let session = ide.start_run_configuration("site", RunMode::Run).unwrap();
    wait_until(&mut ide, "the program", |ide| {
        states(ide, &session) == [ComponentState::Ready]
    });
    let until = Instant::now() + Duration::from_millis(600);
    while Instant::now() < until {
        ide.poll(Instant::now());
        assert!(ide.take_run_pages().is_empty(), "nothing listens yet");
        ide.wait_for_background(Duration::from_millis(20));
    }
    let listener = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let mut opened = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while opened.is_empty() {
        assert!(Instant::now() < deadline, "the page");
        ide.poll(Instant::now());
        opened = ide.take_run_pages();
        ide.wait_for_background(Duration::from_millis(20));
    }
    assert_eq!(opened, [page]);
    ide.stop_run_session(&session).unwrap();

    // Stopped before anything listened: no page, whatever listens later.
    drop(listener);
    quiet(port);
    let session = ide.start_run_configuration("site", RunMode::Run).unwrap();
    wait_until(&mut ide, "the program", |ide| {
        states(ide, &session) == [ComponentState::Ready]
    });
    ide.stop_run_session(&session).unwrap();
    let _listener = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let until = Instant::now() + Duration::from_millis(600);
    while Instant::now() < until {
        ide.poll(Instant::now());
        assert!(ide.take_run_pages().is_empty());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

#[test]
fn a_page_must_be_a_plain_web_address() {
    for bad in ["file:///etc/passwd", "http://me:pw@localhost/"] {
        let mut config = custom("c", "tool");
        config.browser = Some(bad.into());
        let issues = ide_core::runconfig::check(&config, Scope::Private);
        assert!(
            issues
                .iter()
                .any(|i| i.severity == ide_core::runconfig::Severity::Error),
            "{bad}"
        );
    }
}
