//! Workbench commands of the host: the core's command registry, the saved
//! layout and the recent folders.

use std::fs;

use sorite_session_host::workbench::WireLayout;
use sorite_web::owner::{OwnerHandle, OwnerOptions, WorkspaceSwitch};
use sorite_web::protocol::BridgeError;

fn start(dir: &std::path::Path, ws: &str) -> (OwnerHandle, String) {
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.join("config")),
        workspace: Some(dir.join(ws)),
        capacity: None,
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    (owner, g)
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for ws in ["one", "two"] {
        fs::create_dir_all(dir.path().join(ws)).unwrap();
        fs::write(dir.path().join(ws).join("a.txt"), "a\n").unwrap();
    }
    dir
}

#[test]
fn commands_come_from_the_core_registry_and_only_safe_ones_run_there() {
    let dir = fixture();
    let (owner, g) = start(dir.path(), "one");
    let commands = owner.call_blocking(&g, |o| Ok(o.list_commands())).unwrap();
    let save = commands.iter().find(|c| c.id == "file.save").unwrap();
    let chord = save.chord.as_ref().expect("Ctrl+S");
    assert!(chord.primary && !chord.shift && !chord.alt);
    assert_eq!(chord.key, "S");
    assert!(!save.core, "the workbench saves through its replica");
    let palette = commands
        .iter()
        .find(|c| c.id == "view.commandPalette")
        .unwrap();
    // Shown as the platform writes it (the binding is the same chord).
    let expected = if cfg!(target_os = "macos") {
        "Cmd+Shift+P"
    } else {
        "Ctrl+Shift+P"
    };
    assert_eq!(palette.shortcut.as_deref(), Some(expected));
    // Trust is never run by the core for the page: it needs the dialog.
    let trust = commands.iter().find(|c| c.id == "workspace.trust").unwrap();
    assert!(!trust.core);
    let err = owner
        .call_blocking(&g, |o| o.execute_command("workspace.trust", None))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
    assert!(
        !owner
            .call_blocking(&g, |o| Ok(o.hello()))
            .unwrap()
            .workspace
            .unwrap()
            .trusted
    );
    let err = owner
        .call_blocking(&g, |o| o.execute_command("no.such.command", None))
        .unwrap_err();
    assert!(matches!(err, BridgeError::NotFound(_)), "{err:?}");
    owner
        .call_blocking(&g, |o| o.execute_command("language.restartServers", None))
        .unwrap();
}

/// PF-007: the workbench's own commands are registered in the core's
/// registry (frontend kind), listed after the built-ins and extension
/// commands exactly as the page used to append them, and never run by the
/// core.
#[test]
fn workbench_commands_are_registered_in_the_core_registry() {
    use sorite_session_host::commands::{WEB_COMMANDS, WireMenu};
    let dir = fixture();
    let (owner, g) = start(dir.path(), "one");
    let commands = owner.call_blocking(&g, |o| Ok(o.list_commands())).unwrap();
    let web: Vec<_> = commands
        .iter()
        .skip_while(|c| c.id != WEB_COMMANDS[0].0)
        .collect();
    assert_eq!(
        web.len(),
        WEB_COMMANDS.len(),
        "the workbench's commands come last"
    );
    for (c, (id, title, category, when)) in web.iter().zip(WEB_COMMANDS) {
        assert_eq!((c.id.as_str(), c.title.as_str()), (*id, *title));
        assert_eq!(c.category, *category);
        assert_eq!(c.when.len(), when.len());
        assert_eq!(c.menus, [WireMenu::Palette]);
        assert!(!c.core && c.extension.is_none() && !c.needs_trust);
        assert!(c.chord.is_none() && c.default_shortcut.is_none() && c.icon.is_none());
        let id = c.id.clone();
        let err = owner
            .call_blocking(&g, move |o| o.execute_command(&id, None))
            .unwrap_err();
        assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
    }
}

/// Commands carry their metadata to the page; contexts and permissions
/// are checked by the core whatever the page says; `hello` lists the
/// capability contracts and the contract digest (version skew).
#[test]
fn command_metadata_contexts_and_contract_versions_reach_the_page() {
    use sorite_session_host::commands::{WireCommandContext, WireInvocation, WireMenu};
    let dir = fixture();
    fs::create_dir_all(dir.path().join("config/extensions/cmd")).unwrap();
    fs::write(
        dir.path().join("config/extensions/cmd/extension.toml"),
        "manifest_version = 3\nid = \"test.cmd\"\nname = \"Cmd\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
         [[contributes.commands]]\nid = \"wrap\"\ntitle = \"Wrap\"\naction = { insert_text = \"[]\" }\n\
         category = \"Edit\"\nwhen = [\"selection\"]\nmenus = [\"editorContext\"]\n",
    )
    .unwrap();
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(dir.path().join("one")),
        contract_digest: Some("abc".into()),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let commands = owner.call_blocking(&g, |o| Ok(o.list_commands())).unwrap();
    let build = commands.iter().find(|c| c.id == "tasks.build").unwrap();
    assert_eq!(build.category, "Run");
    assert!(build.needs_trust);
    assert_eq!(build.capabilities, ["sorite.language.tasks"]);
    let wrap = commands.iter().find(|c| c.id == "test.cmd/wrap").unwrap();
    assert_eq!(wrap.menus, [WireMenu::EditorContext]);
    assert!(wrap.when.contains(&WireCommandContext::Selection));
    assert!(wrap.core);

    let opened = owner
        .call_deferred_blocking(&g, |o, r| o.open_document("a.txt", None, r))
        .unwrap();
    let doc = opened.doc.clone();
    let d = doc.clone();
    let err = owner
        .call_blocking(&g, move |o| {
            o.execute_command_in("test.cmd/wrap", Some(&d), WireInvocation::default())
        })
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Refused(why) if why.contains("select")),
        "{err:?}"
    );
    let d = doc.clone();
    owner
        .call_blocking(&g, move |o| {
            o.execute_command_in(
                "test.cmd/wrap",
                Some(&d),
                WireInvocation {
                    selection: true,
                    ..WireInvocation::default()
                },
            )
        })
        .unwrap();
    let err = owner
        .call_blocking(&g, |o| {
            o.execute_command_in(
                "test.cmd/wrap",
                None,
                WireInvocation {
                    explorer_file: true,
                    explorer_folder: true,
                    ..WireInvocation::default()
                },
            )
        })
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");

    let hello = owner.call_blocking(&g, |o| Ok(o.hello())).unwrap();
    assert_eq!(hello.contract.as_deref(), Some("abc"));
    let testing = hello
        .contracts
        .iter()
        .find(|c| c.id == "sorite.testing")
        .unwrap();
    assert!(testing.unsupported.is_some());
    let tasks = hello
        .contracts
        .iter()
        .find(|c| c.id == "sorite.language.tasks")
        .unwrap();
    assert_eq!((tasks.version, tasks.unsupported.as_deref()), (3, None));
}

#[test]
fn layout_and_recent_folders_persist_and_recent_reopens_by_index() {
    let dir = fixture();
    let (owner, g) = start(dir.path(), "one");
    let info = owner.call_blocking(&g, |o| Ok(o.workbench_info())).unwrap();
    assert_eq!(info.recent.len(), 1);
    assert_eq!(info.recent[0].name, "one");
    assert!(info.layout.sidebar_visible);
    let saved = owner
        .call_blocking(&g, |o| {
            o.save_layout(WireLayout {
                sidebar_visible: false,
                sidebar_width: 99_999,
                panel_visible: true,
                panel_height: 300,
                activity: "explorer".into(),
                right_visible: true,
                right_width: 10,
                right_activity: "no spaces!".into(),
                panel_activity: "terminal".into(),
                docks: [
                    ("history".to_owned(), "right".to_owned()),
                    ("problems".to_owned(), "sideways".to_owned()),
                ]
                .into(),
                order: vec!["search".into(), "explorer".into(), "search".into()],
                zen: false,
            })
        })
        .unwrap();
    assert_eq!(saved.sidebar_width, 800, "clamped");
    assert_eq!(saved.right_width, 120, "clamped");
    assert_eq!(saved.right_activity, "ai", "an unusable id is the default");
    assert_eq!(
        saved.docks.into_iter().collect::<Vec<_>>(),
        [("history".to_owned(), "right".to_owned())],
        "only real docks are kept"
    );
    assert_eq!(saved.order, ["search", "explorer"], "no duplicates");
    drop(owner);
    // Another session: the layout is back, and "two" goes first.
    let (owner, g) = start(dir.path(), "two");
    let info = owner.call_blocking(&g, |o| Ok(o.workbench_info())).unwrap();
    assert!(!info.layout.sidebar_visible && info.layout.panel_visible);
    let names: Vec<_> = info.recent.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["two", "one"]);
    let err = owner
        .call_blocking(&g, |o| o.open_recent(5, false))
        .unwrap_err();
    assert!(matches!(err, BridgeError::NotFound(_)), "{err:?}");
    let reply = owner
        .call_blocking(&g, |o| o.open_recent(1, false))
        .unwrap();
    assert!(
        matches!(&reply, WorkspaceSwitch::Opened { workspace } if workspace.name == "one"),
        "{reply:?}"
    );
    let info = owner.call_blocking(&g, |o| Ok(o.workbench_info())).unwrap();
    assert_eq!(info.recent[0].name, "one");
    // "one" kept the layout saved while it was open (right rail shown).
    assert!(info.layout.right_visible);
    // Back in "two": save a layout of its own without the right rail.
    let reply = owner
        .call_blocking(&g, |o| o.open_recent(1, false))
        .unwrap();
    assert!(matches!(&reply, WorkspaceSwitch::Opened { workspace } if workspace.name == "two"));
    let mut other = owner
        .call_blocking(&g, |o| Ok(o.workbench_info()))
        .unwrap()
        .layout;
    other.right_visible = false;
    owner.call_blocking(&g, |o| o.save_layout(other)).unwrap();
    // "one" still opens with its own layout, not the last one saved.
    owner
        .call_blocking(&g, |o| o.open_recent(1, false))
        .unwrap();
    let info = owner.call_blocking(&g, |o| Ok(o.workbench_info())).unwrap();
    assert_eq!(info.recent[0].name, "one");
    assert!(info.layout.right_visible, "one's own layout");
}
