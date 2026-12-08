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
            })
        })
        .unwrap();
    assert_eq!(saved.sidebar_width, 800, "clamped");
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
}
