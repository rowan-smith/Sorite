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

/// A project's requirements reach the page with their explanation, and
/// a choice is made by naming a listed candidate, never a path.
#[test]
fn requirements_and_choices_through_the_host() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let home = base.join("home");
    let ws = base.join("ws");
    fs::create_dir_all(&ws).unwrap();
    let dotnet = home.join(".dotnet");
    script(&dotnet.join("dotnet"), "exit 1");
    for sdk in ["8.0.404", "8.0.100"] {
        fs::create_dir_all(dotnet.join("sdk").join(sdk)).unwrap();
    }
    fs::write(
        ws.join("app.csproj"),
        "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFramework>net8.0</TargetFramework></PropertyGroup></Project>",
    )
    .unwrap();
    fs::write(ws.join("global.json"), r#"{"sdk":{"version":"8.0.100"}}"#).unwrap();
    let env = BTreeMap::from([("PATH".to_owned(), String::new())]);
    let mut host = Host::new(Os::current(), Arch::current(), Some(home), env);
    host.system_root = Some(base.join("system-root"));
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(base.join("config")),
        workspace: Some(ws),
        toolchain_host: Some(host),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let deadline = Instant::now() + Duration::from_secs(20);
    let wire = loop {
        let w = owner
            .call_blocking(&g, |o| o.toolchain_requirements())
            .unwrap();
        if !w.reading
            && w.projects
                .first()
                .is_some_and(|p| !p.requirements.is_empty())
        {
            break w;
        }
        assert!(Instant::now() < deadline, "{w:#?}");
        std::thread::sleep(Duration::from_millis(20));
    };
    let project = &wire.projects[0];
    let sdk = project
        .requirements
        .iter()
        .find(|r| r.tool == "dotnet-sdk" && r.deciding)
        .unwrap();
    assert_eq!(sdk.file.as_deref(), Some("global.json"));
    assert_eq!(sdk.outcome, "chosen");
    // latestPatch from 8.0.100: the newest patch of the 8.0.1xx band,
    // which is 8.0.100 here (8.0.404 is another band).
    assert_eq!(
        sdk.chosen.as_ref().unwrap().version.as_deref(),
        Some("8.0.100")
    );
    assert_eq!(sdk.candidates.len(), 2);

    let id = project.project.clone();
    let pick = sdk
        .candidates
        .iter()
        .position(|c| c.version.as_deref() == Some("8.0.404"))
        .unwrap();
    let stale = owner.call_blocking(&g, {
        let id = id.clone();
        move |o| o.toolchain_select(&id, "dotnet-sdk", Some(pick), Some("/elsewhere/dotnet"))
    });
    assert!(matches!(stale, Err(BridgeError::Refused(_))));
    let exe = sdk.candidates[pick].executable.clone();
    owner
        .call_blocking(&g, {
            let id = id.clone();
            move |o| o.toolchain_select(&id, "dotnet-sdk", Some(pick), Some(&exe))
        })
        .unwrap();
    let after = owner
        .call_blocking(&g, |o| o.toolchain_requirements())
        .unwrap();
    let sdk = after.projects[0]
        .requirements
        .iter()
        .find(|r| r.tool == "dotnet-sdk" && r.deciding)
        .unwrap();
    assert_eq!(
        sdk.chosen.as_ref().unwrap().version.as_deref(),
        Some("8.0.404")
    );
    assert!(sdk.explanation.contains("you selected it"));
    // The selection does not fit global.json: reported.
    assert!(!sdk.problems.is_empty());

    // The task environment the page previews (013D): the chosen SDK's
    // folder first; nothing runs.
    let env = owner
        .call_blocking(&g, {
            let id = id.clone();
            move |o| o.toolchain_environment(Some(&id))
        })
        .unwrap();
    assert_eq!(
        env.path.first().map(String::as_str),
        env.tool_dirs.first().map(|d| d.dir.as_str())
    );
    assert!(
        env.tool_dirs
            .iter()
            .any(|d| d.dir == dotnet.display().to_string()),
        "{env:?}"
    );
    let missing = owner.call_blocking(&g, |o| o.toolchain_environment(Some("no-such-project")));
    assert!(matches!(missing, Err(BridgeError::NotFound(_))));

    // Overrides: unknown tools and missing paths are refused; a set one is
    // listed as set from the view and can be cleared.
    let refused = owner.call_blocking(&g, |o| o.toolchain_set_override("nope", None));
    assert!(matches!(refused, Err(BridgeError::Refused(_))));
    let node = base.join("tools/node");
    script(&node, "echo v22.0.0");
    owner
        .call_blocking(&g, {
            let node = node.clone();
            move |o| o.toolchain_set_override("node", Some(&node))
        })
        .unwrap();
    let list = owner.call_blocking(&g, |o| o.toolchain_list()).unwrap();
    assert!(list.tools.iter().any(|t| t == "node"));
    assert!(
        list.overrides
            .iter()
            .any(|o| o.tool == "node" && o.from_view && o.path == node.display().to_string())
    );
    owner
        .call_blocking(&g, |o| o.toolchain_set_override("node", None))
        .unwrap();
    let list = owner.call_blocking(&g, |o| o.toolchain_list()).unwrap();
    assert!(list.overrides.is_empty());
}

/// Managed installations through the host (013C): the page sees the
/// catalogue, and nothing is downloaded or removed without the native
/// host's confirmation (the `confirmed` flag only `src-tauri` sets) or
/// consent remembered for an enabled source.
#[test]
fn managed_installs_need_the_native_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let managed = owner.call_blocking(&g, |o| o.toolchain_managed()).unwrap();
    assert!(
        managed
            .catalogue
            .iter()
            .any(|t| t.tool == "node" && t.class == "download")
    );
    assert!(
        managed
            .catalogue
            .iter()
            .any(|t| t.tool == "python" && t.class == "guided")
    );
    assert!(managed.enabled_sources.is_empty());
    assert!(managed.installed.is_empty());
    // Sources are off by default: no plan, no install even if confirmed.
    let err = owner
        .call_blocking(&g, |o| o.toolchain_plan("node", None))
        .unwrap_err();
    assert!(format!("{err:?}").contains("not enabled"), "{err:?}");
    let err = owner
        .call_blocking(&g, |o| {
            o.toolchain_install("node", None, false, false, true)
        })
        .unwrap_err();
    assert!(format!("{err:?}").contains("not enabled"), "{err:?}");
    // Enabled, but unconfirmed and not remembered: refused.
    fs::write(
        dir.path().join("config/settings.toml"),
        "[toolchains]\nsources = [\"nodejs\"]\n",
    )
    .unwrap();
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let plan = owner
        .call_blocking(&g, |o| o.toolchain_plan("node", None))
        .unwrap();
    assert_eq!(plan.host, "nodejs.org");
    assert!(!plan.remembered);
    let text = sorite_web::managed::confirmation_text(&plan, false);
    assert!(
        text.contains("nodejs.org") && text.contains("MIT") && text.contains(&plan.destination)
    );
    let err = owner
        .call_blocking(&g, |o| {
            o.toolchain_install("node", None, false, true, false)
        })
        .unwrap_err();
    assert!(format!("{err:?}").contains("confirmation"), "{err:?}");
    let err = owner
        .call_blocking(&g, |o| o.toolchain_remove("/anything", false))
        .unwrap_err();
    assert!(format!("{err:?}").contains("confirmation"), "{err:?}");
    assert!(
        owner
            .call_blocking(&g, |o| o.toolchain_managed())
            .unwrap()
            .jobs
            .is_empty()
    );
}
