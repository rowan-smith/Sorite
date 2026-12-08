//! Multi-root workspaces through the host: label-qualified wire paths,
//! documents renamed when the number of folders crosses one, per-folder
//! permissions bound to the folder the host confirmed, removal with
//! unsaved changes refused, and saved workspace files (a damaged one
//! changes nothing).

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sorite_web::files::{FolderReply, WireEntry};
use sorite_web::owner::{OwnerHandle, OwnerOptions, WorkspaceInfo};
use sorite_web::protocol::{BridgeError, Event};
use sorite_web::roots::RootsReply;

struct Session {
    _dir: tempfile::TempDir,
    base: PathBuf,
    owner: OwnerHandle,
    g: String,
    events: mpsc::Receiver<Event>,
}

fn session() -> Session {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    for (folder, file) in [("app", "main.rs"), ("lib", "lib.rs"), ("app2/app", "x.rs")] {
        fs::create_dir_all(base.join(folder)).unwrap();
        fs::write(base.join(folder).join(file), "fn f() {}\n").unwrap();
    }
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(base.join("config")),
        workspace: Some(base.join("app")),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let (tx, events) = mpsc::channel();
    owner
        .call_blocking(&g, move |o| {
            o.set_sink(Box::new(move |e| {
                let _ = tx.send(e);
            }));
            Ok(())
        })
        .unwrap();
    Session {
        _dir: dir,
        base,
        owner,
        g,
        events,
    }
}

fn wait_for(s: &Session, what: &str, mut f: impl FnMut(&Event) -> bool) -> Event {
    let deadline = Instant::now() + Duration::from_secs(20);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        if let Ok(e) = s.events.recv_timeout(left)
            && f(&e)
        {
            return e;
        }
    }
    panic!("timed out waiting for {what}");
}

fn info(s: &Session) -> WorkspaceInfo {
    s.owner
        .call_blocking(&s.g, |o| Ok(o.hello().workspace.unwrap()))
        .unwrap()
}

fn add(s: &Session, folders: &[&str]) -> WorkspaceInfo {
    add_seeing(s, folders).0
}

/// Add folders; also the events before `rootsChanged`.
fn add_seeing(s: &Session, folders: &[&str]) -> (WorkspaceInfo, Vec<Event>) {
    let folders: Vec<PathBuf> = folders.iter().map(|f| s.base.join(f)).collect();
    let reply = s
        .owner
        .call_blocking(&s.g, move |o| o.add_roots(folders))
        .unwrap();
    assert_eq!(reply, RootsReply::Pending);
    let mut seen = Vec::new();
    match wait_for(s, "rootsChanged", |e| {
        seen.push(e.clone());
        matches!(e, Event::RootsChanged { .. })
    }) {
        Event::RootsChanged { workspace } => (workspace, seen),
        _ => unreachable!(),
    }
}

fn listed(s: &Session, path: &str) -> Vec<WireEntry> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let p = path.to_owned();
        match s
            .owner
            .call_blocking(&s.g, move |o| o.list_folder(&p))
            .unwrap()
        {
            FolderReply::Listed { entries, .. } => return entries,
            FolderReply::Loading => {
                assert!(Instant::now() < deadline, "{path} never listed");
                let _ = s.events.recv_timeout(Duration::from_millis(100));
            }
        }
    }
}

#[test]
fn several_folders_have_labelled_paths_and_documents_follow() {
    let s = session();
    let opened = s
        .owner
        .call_deferred_blocking(&s.g, |o, r| o.open_document("main.rs", None, r))
        .unwrap();
    assert_eq!(opened.path, "main.rs");
    assert_eq!(info(&s).roots.len(), 1);

    // A second `app` folder gets a unique label; the open document is
    // renamed to its label-qualified path.
    let (workspace, seen) = add_seeing(&s, &["lib", "app2/app"]);
    let labels: Vec<_> = workspace.roots.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["app", "lib", "app (2)"]);
    assert!(
        seen.iter().any(|e| matches!(e, Event::DocumentRenamed { doc, path, .. } if *doc == opened.doc && path == "app/main.rs")),
        "{seen:?}"
    );

    // The top level lists the folders; paths start with a label.
    let top: Vec<_> = listed(&s, "").into_iter().map(|e| e.path).collect();
    assert_eq!(top, ["app", "lib", "app (2)"]);
    let lib: Vec<_> = listed(&s, "lib").into_iter().map(|e| e.path).collect();
    assert_eq!(lib, ["lib/lib.rs"]);
    let other = s
        .owner
        .call_deferred_blocking(&s.g, |o, r| o.open_document("app (2)/x.rs", None, r))
        .unwrap();
    assert_eq!(other.path, "app (2)/x.rs");
    for bad in [
        "main.rs",
        "nope/x.rs",
        "../lib/lib.rs",
        "lib/../app/main.rs",
    ] {
        let b = bad.to_owned();
        let err = s
            .owner
            .call_deferred_blocking(&s.g, move |o, r| o.open_document(&b, None, r))
            .unwrap_err();
        assert!(
            matches!(err, BridgeError::NotFound(_) | BridgeError::Invalid(_)),
            "{bad}: {err:?}"
        );
    }

    // Reorder: ids and labels stay; the primary root changes.
    let lib_id = workspace.roots[1].id.clone();
    let id = lib_id.clone();
    let reply = s
        .owner
        .call_blocking(&s.g, move |o| o.move_root(&id, 0))
        .unwrap();
    let RootsReply::Changed { workspace } = reply else {
        panic!("{reply:?}")
    };
    assert_eq!(workspace.roots[0].id, lib_id);
    assert_eq!(workspace.roots[0].label, "lib");

    // Removing the other folders: one left, so paths lose the label.
    for id in [&workspace.roots[1].id, &workspace.roots[2].id] {
        let id = id.clone();
        let reply = s
            .owner
            .call_blocking(&s.g, move |o| o.remove_root(&id))
            .unwrap();
        assert!(matches!(reply, RootsReply::Changed { .. }), "{reply:?}");
    }
    wait_for(
        &s,
        "documentClosed",
        |e| matches!(e, Event::DocumentClosed { doc } if *doc == opened.doc),
    );
    let top: Vec<_> = listed(&s, "").into_iter().map(|e| e.path).collect();
    assert_eq!(top, ["lib.rs"]);
}

#[test]
fn removal_with_unsaved_changes_and_permissions_stay_per_folder() {
    let s = session();
    let workspace = add(&s, &["lib"]);
    let lib = workspace.roots[1].clone();
    let opened = s
        .owner
        .call_deferred_blocking(&s.g, |o, r| o.open_document("lib/lib.rs", None, r))
        .unwrap();
    let path = s.base.join("lib/lib.rs");
    s.owner
        .call_blocking(&s.g, move |o| {
            let id = o.ide.documents().find(|d| d.path == path).unwrap().id;
            o.ide
                .edit(id, ide_core::text::EditCommand::Insert("x".into()));
            Ok(())
        })
        .unwrap();
    let _ = opened;
    let id = lib.id.clone();
    let reply = s
        .owner
        .call_blocking(&s.g, move |o| o.remove_root(&id))
        .unwrap();
    assert_eq!(
        reply,
        RootsReply::Unsaved {
            paths: vec!["lib/lib.rs".into()]
        }
    );
    assert_eq!(info(&s).roots.len(), 2, "nothing changed");

    // A grant confirmed for `lib` applies to `lib` only.
    let (id, folder) = (lib.id.clone(), s.base.join("lib"));
    let workspace = s
        .owner
        .call_blocking(&s.g, move |o| {
            o.set_root_permission(
                &id,
                ide_core::trust::Permission::WorkspaceExecution,
                true,
                &folder,
            )
        })
        .unwrap();
    let trusted: Vec<_> = workspace.roots.iter().map(|r| r.trusted).collect();
    assert_eq!(trusted, [false, true]);
    assert!(!workspace.trusted, "the primary folder is not trusted");
    // A confirmation for another folder than the id names changes nothing.
    let (id, folder) = (lib.id.clone(), s.base.join("app"));
    let err = s
        .owner
        .call_blocking(&s.g, move |o| {
            o.set_root_permission(
                &id,
                ide_core::trust::Permission::ExternalSharing,
                false,
                &folder,
            )
        })
        .unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
    assert!(info(&s).roots.iter().all(|r| r.sharing));
}

#[test]
fn saved_workspace_files_reopen_and_damaged_ones_change_nothing() {
    let s = session();
    add(&s, &["lib"]);
    let file = s.base.join("both.sorite-workspace");
    let f = file.clone();
    let reply = s
        .owner
        .call_blocking(&s.g, move |o| o.save_workspace_file(&f))
        .unwrap();
    let RootsReply::Changed { workspace } = reply else {
        panic!("{reply:?}")
    };
    assert_eq!(
        workspace.definition.as_deref(),
        Some("both.sorite-workspace")
    );

    // Damaged: a notice, and the workspace stays.
    let damaged = s.base.join("bad.sorite-workspace");
    fs::write(&damaged, "version = 1\n[[roots]]\nnope = 3\n").unwrap();
    let reply = s
        .owner
        .call_blocking(&s.g, move |o| o.open_workspace_file(&damaged, false))
        .unwrap();
    assert_eq!(reply, RootsReply::Pending);
    wait_for(&s, "notice", |e| matches!(e, Event::Notice { .. }));
    assert_eq!(info(&s).roots.len(), 2);

    // Switch to a single folder, then reopen the saved file.
    let other = s.base.join("app2/app");
    let switched = s
        .owner
        .call_blocking(&s.g, move |o| o.switch_workspace(&other, false))
        .unwrap();
    assert!(format!("{switched:?}").contains("Opened"));
    assert_eq!(info(&s).roots.len(), 1);
    let reply = s
        .owner
        .call_blocking(&s.g, move |o| o.open_workspace_file(&file, false))
        .unwrap();
    assert_eq!(reply, RootsReply::Pending);
    // (The switch above announced a single-folder workspace first.)
    let Event::WorkspaceChanged { workspace } = wait_for(
        &s,
        "workspaceChanged",
        |e| matches!(e, Event::WorkspaceChanged { workspace } if workspace.roots.len() > 1),
    ) else {
        unreachable!()
    };
    let labels: Vec<_> = workspace.roots.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["app", "lib"]);
    assert_eq!(
        workspace.definition.as_deref(),
        Some("both.sorite-workspace")
    );
}

#[test]
fn unknown_root_ids_and_the_last_folder_are_refused() {
    let s = session();
    let only = info(&s).roots[0].id.clone();
    let err = s
        .owner
        .call_blocking(&s.g, move |o| o.remove_root(&only))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
    assert_eq!(info(&s).roots.len(), 1);
    for id in ["", "x", "99999", "-1"] {
        let i = id.to_owned();
        let err = s
            .owner
            .call_blocking(&s.g, move |o| o.remove_root(&i))
            .unwrap_err();
        assert!(
            matches!(err, BridgeError::Invalid(_) | BridgeError::NotFound(_)),
            "{id}: {err:?}"
        );
    }
}
