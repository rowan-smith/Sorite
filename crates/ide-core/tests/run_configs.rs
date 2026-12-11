//! Run and debug configurations (Phase 3 018): files, precedence,
//! editing, persistence across sessions, secrets and damaged files.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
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
    }
}

fn open(f: &Fixture) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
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

    // The secret value is only in the owner-only secrets file.
    let shared = fs::read_to_string(f.root.join(".sorite/run.toml")).unwrap();
    let private = fs::read_to_string(f.config.join("run-configurations.toml")).unwrap();
    assert!(!shared.contains("hunter2") && !private.contains("hunter2"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(f.config.join("run-secrets.toml"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "secrets readable by the owner only");
    }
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
