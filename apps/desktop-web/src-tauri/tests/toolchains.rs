//! Toolchains through the host (Phase 3 task 013A): nothing is discovered
//! until something needs it; `toolchain_list` activates every ecosystem,
//! a snapshot arrives with `toolchainsChanged`, and the listing marks the
//! core's choice for each tool and says what is missing. The machine is
//! synthetic: a fake home with a pyenv Python and an empty `PATH`
//! (the machine's own system locations are still looked at).
#![cfg(unix)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ide_core::toolchains::{Arch, Host, Os};
use sorite_web::owner::{Owner, OwnerHandle, OwnerOptions};
use sorite_web::protocol::{BridgeError, Event};
use sorite_web::toolchains::WireToolchains;

type Call = Box<dyn FnOnce(&mut Owner) -> Result<WireToolchains, BridgeError> + Send>;

fn script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn the_listing_activates_discovery_and_follows_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let ws = dir.path().join("ws");
    let empty = dir.path().join("empty-bin");
    fs::create_dir_all(&ws).unwrap();
    fs::create_dir_all(&empty).unwrap();
    script(
        &home.join(".pyenv/versions/3.12.1/bin/python3"),
        "echo Python 3.12.1",
    );
    let env = BTreeMap::from([("PATH".to_owned(), empty.display().to_string())]);
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws),
        toolchain_host: Some(Host::new(Os::current(), Arch::current(), Some(home), env)),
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
    let call = |f: Call| owner.call_blocking(&g, f).unwrap();
    let changed = |events: &mpsc::Receiver<Event>, within: Duration| {
        let deadline = Instant::now() + within;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            match events.recv_timeout(left) {
                Ok(Event::ToolchainsChanged) => return true,
                Ok(_) => {}
                Err(_) => return false,
            }
        }
        false
    };

    // Lazy: an empty workspace with no projects needs no toolchain.
    assert!(!changed(&events, Duration::from_millis(500)));

    let first = call(Box::new(|o| o.toolchain_list()));
    assert!(first.ecosystems.iter().any(|e| e == "python"));
    assert!(first.ecosystems.iter().any(|e| e == "rust"));
    assert!(first.ecosystems.iter().any(|e| e == "git"));
    assert!(
        changed(&events, Duration::from_secs(20)),
        "no snapshot event"
    );
    let list = loop {
        let list = call(Box::new(|o| o.toolchain_list()));
        if !list.discovering {
            break list;
        }
        assert!(
            changed(&events, Duration::from_secs(20)),
            "discovery never ended"
        );
    };
    // This machine's own system locations are listed too; the
    // synthetic pyenv Python ranks above them and is the choice.
    let pyenv: Vec<_> = list
        .installations
        .iter()
        .filter(|i| i.tool == "python" && i.origin.contains("pyenv"))
        .collect();
    assert_eq!(pyenv.len(), 1, "{:#?}", list.installations);
    assert_eq!(pyenv[0].version.as_deref(), Some("3.12.1"));
    assert_eq!(pyenv[0].version_from, "from the installation folder");
    assert!(pyenv[0].preferred);
    assert_eq!(pyenv[0].health, "ok");
    for tool in ["python", "rustc", "git"] {
        let preferred = list
            .installations
            .iter()
            .filter(|i| i.tool == tool && i.preferred)
            .count();
        let missing = list.diagnostics.iter().any(|d| d.tool == tool);
        // Each tool is either chosen once or reported missing.
        assert!(
            (preferred == 1) != missing,
            "{tool}: {preferred} preferred, missing {missing}"
        );
    }
    assert!(matches!(
        list.shell_import,
        sorite_web::toolchains::WireShellImport::Off
    ));

    // Rediscovery on request produces a newer snapshot.
    owner
        .call_blocking(&g, |o| o.toolchain_rediscover())
        .unwrap();
    assert!(
        changed(&events, Duration::from_secs(20)),
        "no rediscovery event"
    );
}
