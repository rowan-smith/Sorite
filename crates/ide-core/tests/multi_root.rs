//! Phase 3 task 002: multi-root workspaces. One fixture with overlapping,
//! aliased and unrelated roots, a nested denial, two languages, a root
//! removed while work is in flight, one document reached twice, a damaged
//! saved workspace and reopening. Proves that nothing runs or is shared
//! across roots on another root's authority. Uses the fake language server
//! and fake process; nothing real is executed.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::ai::host::{AiHost, ContextRequest, HostError};
use ide_core::config::ConfigPaths;
use ide_core::languages::LanguageId;
use ide_core::languages::lsp::ServerConfig;
use ide_core::languages::provider::TaskAction;
use ide_core::roots::RootError;
use ide_core::tasks::{TaskCommand, TaskConfig};
use ide_core::text::EditCommand;
use ide_core::trust::Permission;
use ide_core::workspace::RootId;
use ide_core::{Ide, IdeOptions};

fn built(package: &str, bin: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("{bin}{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", package, "--bin", bin])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

struct Fixture {
    _dir: tempfile::TempDir,
    base: PathBuf,
    /// Trusted root `app` (Rust and Python files).
    app: PathBuf,
    /// A folder inside `app`, also opened as its own root, explicitly
    /// restricted with sharing off.
    vendor: PathBuf,
    /// An unrelated root nobody trusted.
    other: PathBuf,
    ide: Ide,
}

fn fake_server() -> ServerConfig {
    ServerConfig {
        id: "fake".into(),
        command: built("ide-languages", "ide-fake-lsp"),
        args: Vec::new(),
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
    }
}

fn new_ide(config: &Path) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(config.to_path_buf()));
    options.server_overrides = vec![
        (LanguageId::new("rust"), Some(fake_server())),
        (LanguageId::new("python"), Some(fake_server())),
    ];
    Ide::new(options)
}

/// Poll until `done` or the deadline; returns the notices seen.
fn settle_until(ide: &mut Ide, mut done: impl FnMut(&Ide) -> bool) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut notices = Vec::new();
    loop {
        for event in ide.poll(Instant::now()) {
            if let ide_core::IdeEvent::Notice(n) = event {
                notices.push(n.text().to_owned());
            }
        }
        notices.extend(ide.take_notices().iter().map(|n| n.text().to_owned()));
        if done(ide) {
            return notices;
        }
        assert!(Instant::now() < deadline, "timed out");
        for event in ide.wait_for_background(Duration::from_millis(10)) {
            if let ide_core::IdeEvent::Notice(n) = event {
                notices.push(n.text().to_owned());
            }
        }
    }
}

fn settle(ide: &mut Ide) {
    let deadline = Instant::now() + Duration::from_millis(400);
    while Instant::now() < deadline {
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(10));
    }
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let app = base.join("app");
    let vendor = app.join("vendor");
    let other = base.join("other");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::create_dir_all(&vendor).unwrap();
    fs::create_dir_all(&other).unwrap();
    fs::write(app.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(app.join("tool.py"), "print('app')\n").unwrap();
    fs::write(vendor.join("lib.rs"), "fn vendor_canary() {}\n").unwrap();
    fs::write(other.join("other.rs"), "fn other_canary() {}\n").unwrap();
    let mut ide = new_ide(&base.join("config"));
    // Decisions as a user would have made them on earlier visits: the
    // vendored folder restricted and not shared, `app` trusted.
    ide.open_workspace(&vendor).unwrap();
    ide.set_workspace_trust(false).unwrap();
    ide.set_workspace_sharing(false).unwrap();
    ide.open_workspace(&app).unwrap();
    ide.set_workspace_trust(true).unwrap();
    Fixture {
        _dir: dir,
        base,
        app,
        vendor,
        other,
        ide,
    }
}

fn add(ide: &mut Ide, folders: &[&Path]) -> Vec<String> {
    let before = ide.roots_generation();
    ide.add_roots(folders.iter().map(|p| p.to_path_buf()).collect())
        .unwrap();
    assert!(ide.roots_pending(), "resolved in the background");
    let notices = settle_until(ide, |ide| !ide.roots_pending());
    assert!(ide.roots_generation() > before, "{notices:?}");
    notices
}

fn id_of(ide: &Ide, path: &Path) -> RootId {
    ide.roots()
        .iter()
        .find(|r| r.root() == path)
        .map(|r| r.id())
        .unwrap()
}

fn custom_task(ide: &mut Ide) -> ide_core::tasks::TaskId {
    let mut config = TaskConfig::custom(
        "probe",
        TaskAction::Run,
        built("ide-process", "ide-fake-proc").to_string_lossy(),
    );
    if let TaskCommand::Custom { args, .. } = &mut config.command {
        *args = vec!["sleep".into()];
    }
    ide.add_custom_task(config).unwrap()
}

#[test]
fn overlapping_aliased_and_unrelated_roots_have_one_owner_each() {
    let mut f = fixture();
    #[cfg(unix)]
    let link = {
        let link = f.base.join("app-alias");
        std::os::unix::fs::symlink(&f.app, &link).unwrap();
        link
    };
    // Without links (Windows CI), the same folder named twice.
    #[cfg(not(unix))]
    let link = f.app.clone();
    let notices = add(&mut f.ide, &[&f.vendor, &f.other, &link]);
    // The alias resolves to `app`, which is already open: skipped.
    assert!(
        notices.iter().any(|n| n.contains("already open")),
        "{notices:?}"
    );
    let roots: Vec<_> = f
        .ide
        .roots()
        .iter()
        .map(|r| r.root().to_path_buf())
        .collect();
    assert_eq!(roots, [f.app.clone(), f.vendor.clone(), f.other.clone()]);
    let labels: Vec<_> = f.ide.roots().iter().map(|r| r.label().to_owned()).collect();
    assert_eq!(labels, ["app", "vendor", "other"]);

    // The deepest root owns a path.
    let owner = |ide: &Ide, p: &Path| ide.owner_root(p).map(|r| r.root().to_path_buf());
    assert_eq!(
        owner(&f.ide, &f.app.join("src/main.rs")),
        Some(f.app.clone())
    );
    assert_eq!(
        owner(&f.ide, &f.vendor.join("lib.rs")),
        Some(f.vendor.clone())
    );
    assert_eq!(
        owner(&f.ide, &f.other.join("other.rs")),
        Some(f.other.clone())
    );
    assert_eq!(owner(&f.ide, &f.base.join("config")), None);

    // One canonical document, however the file is reached.
    let direct = f.ide.open_file(&f.vendor.join("lib.rs")).unwrap();
    #[cfg(unix)]
    {
        let via_alias = f.ide.open_file(&link.join("vendor/lib.rs")).unwrap();
        assert_eq!(direct, via_alias);
    }
    let via_parent = f
        .ide
        .open_file(&f.app.join("src/../vendor/lib.rs"))
        .unwrap();
    assert_eq!(direct, via_parent);
    assert_eq!(f.ide.documents().count(), 1);

    // Reordering keeps ids and labels; the primary root changes.
    let other = id_of(&f.ide, &f.other);
    f.ide.move_root(other, 0).unwrap();
    assert_eq!(f.ide.workspace().unwrap().root(), f.other);
    assert_eq!(f.ide.root(other).unwrap().label(), "other");
    assert_eq!(f.ide.move_root(RootId(999), 0), Err(RootError::UnknownRoot));
}

#[test]
fn no_root_runs_or_shares_on_another_roots_authority() {
    let mut f = fixture();
    add(&mut f.ide, &[&f.vendor, &f.other]);
    let exec = Permission::WorkspaceExecution;
    // `app` is trusted; work there that cannot reach `vendor` is allowed.
    assert!(f.ide.authorize_scope(exec, &f.app.join("src")).is_ok());
    // `vendor` is explicitly denied: refused inside it, and at `app`'s
    // root, which would reach it.
    for scope in [f.vendor.clone(), f.app.clone()] {
        let err = f.ide.authorize_scope(exec, &scope).unwrap_err();
        assert!(err.contains("restricted"), "{err}");
    }
    // `other` never inherits `app`'s grant.
    let err = f.ide.authorize_in(exec, &f.other).unwrap_err();
    assert!(err.contains("other is restricted"), "{err}");
    let other = id_of(&f.ide, &f.other);
    let vendor = id_of(&f.ide, &f.vendor);
    assert!(f.ide.open_terminal_in(other, 24, 80).is_err());
    assert!(f.ide.open_terminal_in(vendor, 24, 80).is_err());
    // A terminal in a subfolder needs its whole root's grant: `app/src`
    // is refused while `app` holds the restricted `vendor`.
    assert!(f.ide.open_terminal_at(&f.app.join("src"), 24, 80).is_err());

    // Language servers: a Rust file in `app/src` gets one (rooted in
    // `app`), files in `vendor` and `other` never do.
    let spawned = f.ide.services_spawned();
    let main = f.ide.open_file(&f.app.join("src/main.rs")).unwrap();
    let vendored = f.ide.open_file(&f.vendor.join("lib.rs")).unwrap();
    let unrelated = f.ide.open_file(&f.other.join("other.rs")).unwrap();
    settle(&mut f.ide);
    assert!(f.ide.service_root_of(vendored).is_none());
    assert!(f.ide.service_root_of(unrelated).is_none());
    // The server for `main.rs` would be rooted at `app`, which contains the
    // restricted `vendor`: it does not start either.
    assert!(f.ide.service_root_of(main).is_none());
    assert_eq!(f.ide.services_spawned(), spawned);

    // Sharing: `vendor` turned sharing off; `app` and `other` share by
    // default, each by its own decision.
    for path in [f.app.join("tool.py"), f.other.join("other.rs")] {
        assert!(
            f.ide
                .ai_context(&ContextRequest::File { path: path.clone() })
                .is_ok(),
            "{path:?}"
        );
    }
    let refused = f.ide.ai_context(&ContextRequest::File {
        path: f.vendor.join("lib.rs"),
    });
    assert!(matches!(refused, Err(HostError::Denied(_))), "{refused:?}");
    let refused = f.ide.ai_context(&ContextRequest::Document {
        document: vendored.as_u64(),
        around_line: None,
    });
    assert!(matches!(refused, Err(HostError::Denied(_))), "{refused:?}");
    // Turning sharing off for `other` changes nothing for `app`.
    f.ide
        .set_root_permission(other, Permission::ExternalSharing, false)
        .unwrap();
    assert!(
        f.ide
            .ai_context(&ContextRequest::File {
                path: f.other.join("other.rs")
            })
            .is_err()
    );
    assert!(
        f.ide
            .ai_context(&ContextRequest::File {
                path: f.app.join("tool.py")
            })
            .is_ok()
    );
}

#[test]
fn revoking_one_root_stops_only_its_work() {
    let mut f = fixture();
    // Without the restricted folder as a decision under `app`: use the
    // unrelated root and trust both.
    let second = f.base.join("second");
    fs::create_dir_all(&second).unwrap();
    add(&mut f.ide, &[&f.other, &second]);
    let other = id_of(&f.ide, &f.other);
    let second_id = id_of(&f.ide, &second);
    f.ide
        .set_root_permission(other, Permission::WorkspaceExecution, true)
        .unwrap();
    f.ide
        .set_root_permission(second_id, Permission::WorkspaceExecution, true)
        .unwrap();
    let auth_other = f
        .ide
        .authorize_in(Permission::WorkspaceExecution, &f.other)
        .unwrap();
    let auth_second = f
        .ide
        .authorize_in(Permission::WorkspaceExecution, &second)
        .unwrap();
    let t_other = f.ide.open_terminal_in(other, 24, 80).unwrap();
    let t_second = f.ide.open_terminal_in(second_id, 24, 80).unwrap();
    // A terminal in a subfolder belongs to its root, and needs the same
    // grant; a folder outside every root is refused.
    std::fs::create_dir_all(second.join("sub")).unwrap();
    let t_sub = f.ide.open_terminal_at(&second.join("sub"), 24, 80).unwrap();
    assert_eq!(f.ide.terminal_root(t_sub), Some(second.as_path()));
    f.ide.close_terminal(t_sub);
    let outside = tempfile::tempdir().unwrap();
    assert!(f.ide.open_terminal_at(outside.path(), 24, 80).is_err());
    // Revoke `other`: its authorisation and terminal end, `second` keeps
    // both.
    f.ide
        .set_root_permission(other, Permission::WorkspaceExecution, false)
        .unwrap();
    assert!(!f.ide.is_authorized(&auth_other));
    assert!(f.ide.is_authorized(&auth_second));
    assert!(f.ide.terminal(t_other).is_none());
    assert!(f.ide.terminal(t_second).is_some());
    assert_eq!(f.ide.terminal_root(t_second), Some(second.as_path()));
}

#[test]
fn removing_a_root_cancels_only_its_work_even_in_flight() {
    let mut f = fixture();
    let second = f.base.join("second");
    fs::create_dir_all(&second).unwrap();
    fs::write(second.join("late.rs"), "fn late() {}\n").unwrap();
    add(&mut f.ide, &[&f.other, &second]);
    let other = id_of(&f.ide, &f.other);
    let second_id = id_of(&f.ide, &second);
    for id in [other, second_id] {
        f.ide
            .set_root_permission(id, Permission::WorkspaceExecution, true)
            .unwrap();
    }
    let keep = f.ide.open_terminal_in(second_id, 24, 80).unwrap();
    let gone = f.ide.open_terminal_in(other, 24, 80).unwrap();
    // A task of `other`: custom tasks run in the primary root, so make
    // `other` primary while starting it, then move it back.
    f.ide.move_root(other, 0).unwrap();
    let task = custom_task(&mut f.ide);
    let run = f.ide.run_task(&task).unwrap();
    f.ide.move_root(other, 1).unwrap();
    settle_until(&mut f.ide, |ide| {
        ide.task_run(run)
            .is_some_and(|r| matches!(r.state, ide_core::tasks::RunState::Running))
    });
    // An open of a file in `other` is still reading when it is removed.
    fs::write(f.other.join("slow.rs"), "fn slow() {}\n").unwrap();
    f.ide.open_file_async(&f.other.join("slow.rs")).unwrap();
    let clean = f.ide.open_file(&f.other.join("other.rs")).unwrap();
    // A dirty document blocks removal; nothing changes.
    f.ide.edit(clean, EditCommand::Insert("// edit\n".into()));
    match f.ide.remove_root(other) {
        Err(RootError::UnsavedDocuments(paths)) => {
            assert_eq!(paths, [f.other.join("other.rs")]);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(f.ide.roots().len(), 3);
    f.ide.undo(clean);
    assert!(!f.ide.document(clean).unwrap().is_dirty());
    let kept_doc = f.ide.open_file(&second.join("late.rs")).unwrap();
    f.ide.remove_root(other).unwrap();
    // Its documents, terminal and task are gone; `second` is untouched.
    assert!(f.ide.document(clean).is_none());
    assert!(f.ide.document(kept_doc).is_some());
    assert!(f.ide.terminal(gone).is_none());
    assert!(f.ide.terminal(keep).is_some());
    settle_until(&mut f.ide, |ide| {
        ide.task_run(run).is_some_and(|r| !r.state.is_active())
    });
    // The in-flight open was dropped, not applied after removal.
    settle(&mut f.ide);
    assert!(
        f.ide.documents().all(|d| !d.path.starts_with(&f.other)),
        "nothing of the removed root reopened"
    );
    let roots: Vec<_> = f
        .ide
        .roots()
        .iter()
        .map(|r| r.root().to_path_buf())
        .collect();
    assert_eq!(roots, [f.app.clone(), second.clone()]);
    assert_eq!(f.ide.remove_root(other), Err(RootError::UnknownRoot));
}

#[test]
fn saved_workspaces_reopen_and_damaged_ones_change_nothing() {
    let mut f = fixture();
    add(&mut f.ide, &[&f.other]);
    let file = f.base.join("team.sorite-workspace");
    f.ide.save_workspace_definition(&file).unwrap();
    assert_eq!(f.ide.workspace_definition(), Some(file.as_path()));
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("path = \"app\""), "{text}");
    assert!(!text.contains("trust"), "no decisions are stored: {text}");

    // A damaged file: an error, and the open workspace stays as it is.
    let broken = f.base.join("broken.sorite-workspace");
    fs::write(
        &broken,
        "version = 1\n[[roots]]\npath = \"app\"\ntrusted = true\n",
    )
    .unwrap();
    f.ide.open_workspace_definition(&broken).unwrap();
    let notices = settle_until(&mut f.ide, |ide| !ide.roots_pending());
    assert!(
        notices
            .iter()
            .any(|n| n.contains("not a valid workspace file")),
        "{notices:?}"
    );
    assert_eq!(f.ide.roots().len(), 2);
    assert_eq!(f.ide.workspace_definition(), Some(file.as_path()));

    // Open something else, then the saved workspace again.
    f.ide.open_workspace(&f.vendor).unwrap();
    assert_eq!(f.ide.roots().len(), 1);
    assert_eq!(f.ide.workspace_definition(), None);
    f.ide.open_workspace_definition(&file).unwrap();
    settle_until(&mut f.ide, |ide| !ide.roots_pending());
    let roots: Vec<_> = f
        .ide
        .roots()
        .iter()
        .map(|r| r.root().to_path_buf())
        .collect();
    assert_eq!(roots, [f.app.clone(), f.other.clone()]);
    // Decisions come from the user's store, not the file: `app` is still
    // trusted, `other` is not.
    assert!(f.ide.roots()[0].trust().is_trusted());
    assert!(!f.ide.roots()[1].trust().is_trusted());
    // The root listings load in the background.
    settle_until(&mut f.ide, |ide| {
        ide.roots()
            .iter()
            .all(|r| r.tree.node(r.tree.root()).children.is_some())
    });

    // Unsaved changes block replacing the workspace, before and after the
    // file is read.
    let doc = f.ide.open_file(&f.app.join("tool.py")).unwrap();
    f.ide.edit(doc, EditCommand::Insert("# edit\n".into()));
    assert!(matches!(
        f.ide.open_workspace_definition(&file),
        Err(RootError::UnsavedDocuments(_))
    ));
}

#[test]
fn projects_and_toolchain_choices_belong_to_their_root() {
    let mut f = fixture();
    // Two Cargo projects with the same relative root in different roots.
    for dir in [&f.app, &f.other] {
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"p\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
    }
    fs::create_dir_all(f.other.join("src")).unwrap();
    fs::write(f.other.join("src/main.rs"), "fn main() {}\n").unwrap();
    f.ide.request_projects().unwrap();
    settle_until(&mut f.ide, |ide| {
        matches!(ide.projects(), ide_core::ProjectsState::Ready(_))
    });
    let single: Vec<String> = match f.ide.projects() {
        ide_core::ProjectsState::Ready(report) => {
            report.projects.iter().map(|p| p.id.clone()).collect()
        }
        _ => unreachable!(),
    };
    assert!(single.iter().all(|id| !id.contains(':')), "{single:?}");

    add(&mut f.ide, &[&f.other]);
    f.ide.request_projects().unwrap();
    settle_until(&mut f.ide, |ide| {
        matches!(ide.projects(), ide_core::ProjectsState::Ready(_))
    });
    let ide_core::ProjectsState::Ready(report) = f.ide.projects() else {
        unreachable!()
    };
    let ids: Vec<(String, PathBuf)> = report
        .projects
        .iter()
        .map(|p| (p.id.clone(), p.root.clone()))
        .collect();
    // Unique, prefixed by the owning root's label, each under its root.
    assert!(
        ids.iter()
            .any(|(id, root)| id.starts_with("app:") && *root == f.app),
        "{ids:?}"
    );
    assert!(
        ids.iter()
            .any(|(id, root)| id.starts_with("other:") && *root == f.other),
        "{ids:?}"
    );
    let unique: std::collections::BTreeSet<_> = ids.iter().map(|(id, _)| id).collect();
    assert_eq!(unique.len(), ids.len());
    assert_eq!(
        ide_core::roots::local_project_id(&ids[0].0),
        single
            .iter()
            .find(|id| ids[0].0.ends_with(id.as_str()))
            .unwrap()
    );
}
