//! Extension management over the bridge, with the egui app's semantics:
//! the installed extensions with an enable switch that persists and
//! rebuilds the contributions, and the active profile's name.

use std::fs;

use sorite_web::extensions::WireExtensionState;
use sorite_web::owner::{OwnerHandle, OwnerOptions};
use sorite_web::protocol::BridgeError;

fn extension(config: &std::path::Path, dir: &str, body: &str) {
    let ext = config.join("extensions").join(dir);
    fs::create_dir_all(&ext).unwrap();
    fs::write(ext.join("extension.toml"), body).unwrap();
}

const HELLO: &str = r#"
manifest_version = 1
id = "me.hello"
name = "Hello"
version = "1.2.0"
engine = "^0.1"

[[contributes.commands]]
id = "hello"
title = "Say hello"
action = { insert_text = "hello" }
"#;

fn start(dir: &std::path::Path) -> (OwnerHandle, String) {
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.join("config")),
        workspace: Some(dir.join("ws")),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    (owner, g)
}

#[test]
fn extensions_list_toggle_persist_and_change_the_commands() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("ws")).unwrap();
    let config = dir.path().join("config");
    extension(&config, "hello", HELLO);
    extension(
        &config,
        "broken",
        "manifest_version = 1\nid = \"me.broken\"\n",
    );
    let (owner, g) = start(dir.path());

    let state = owner
        .call_blocking(&g, |o| Ok(o.extensions_state()))
        .unwrap();
    assert!(state.folder.ends_with("extensions"), "{}", state.folder);
    assert!(!state.profile.is_empty());
    let hello = state.items.iter().find(|e| e.id == "me.hello").unwrap();
    assert_eq!(
        (hello.name.as_str(), hello.version.as_str()),
        ("Hello", "1.2.0")
    );
    assert!(!hello.bundled);
    assert_eq!(hello.state, WireExtensionState::Enabled);
    assert!(
        state
            .items
            .iter()
            .any(|e| matches!(e.state, WireExtensionState::Broken { .. })),
        "{:?}",
        state.items
    );
    let has_hello = |owner: &OwnerHandle| {
        owner
            .call_blocking(&g, |o| Ok(o.list_commands()))
            .unwrap()
            .iter()
            .any(|c| c.extension.as_deref() == Some("me.hello"))
    };
    assert!(has_hello(&owner));

    owner
        .call_blocking(&g, |o| o.set_extension_enabled("me.hello", false))
        .unwrap();
    let state = owner
        .call_blocking(&g, |o| Ok(o.extensions_state()))
        .unwrap();
    let hello = state.items.iter().find(|e| e.id == "me.hello").unwrap();
    assert_eq!(hello.state, WireExtensionState::Disabled);
    assert!(!has_hello(&owner), "its command is gone");

    // Unknown and malformed ids are refused.
    let err = owner
        .call_blocking(&g, |o| o.set_extension_enabled("me.nothing", true))
        .unwrap_err();
    assert!(matches!(err, BridgeError::NotFound(_)), "{err:?}");
    let long = "x".repeat(1000);
    let err = owner
        .call_blocking(&g, move |o| o.set_extension_enabled(&long, true))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    drop(owner);

    // The choice persists in settings.
    let (owner, g) = start(dir.path());
    let state = owner
        .call_blocking(&g, |o| Ok(o.extensions_state()))
        .unwrap();
    let hello = state.items.iter().find(|e| e.id == "me.hello").unwrap();
    assert_eq!(hello.state, WireExtensionState::Disabled);
}
