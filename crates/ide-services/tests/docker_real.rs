//! The Docker service against a real engine (DS-007). Opt-in: needs the
//! Docker CLI and an engine whose socket is `SORITE_TEST_DOCKER` (or the
//! usual one). Without them the tests say so and pass, unless
//! `DOCKER_REAL_REQUIRED` is set, as the real-toolchains CI job does.
//!
//! The limits are checked from the outside: what ran, and what a planted
//! plugin and another engine saw.
#![cfg(all(feature = "docker", unix))]

use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::contracts::{NodeId, ServiceClass, ServiceConnectionId};
use ide_core::credentials::{CredentialChoice, MemoryStore};
use ide_core::services::{AccessAsk, ConnectionState};
use ide_core::{Ide, IdeOptions};
use ide_svc_docker::KIND;

fn socket() -> PathBuf {
    std::env::var_os("SORITE_TEST_DOCKER")
        .map_or_else(|| "/var/run/docker.sock".into(), PathBuf::from)
}

/// Whether there is an engine to test with.
fn engine() -> bool {
    let answers = Command::new("docker")
        .args([
            "--host",
            &format!("unix://{}", socket().display()),
            "version",
        ])
        .output()
        .is_ok_and(|o| o.status.success());
    assert!(
        answers || std::env::var_os("DOCKER_REAL_REQUIRED").is_none(),
        "no Docker engine answers at {}",
        socket().display()
    );
    if !answers {
        eprintln!("skipped: no Docker engine answers");
    }
    answers
}

fn session(base: &Path) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.credentials = CredentialChoice::Store(Arc::new(MemoryStore::default()));
    let mut ide = Ide::new(options);
    ide.services_shown(true);
    ide
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(ide) {
        assert!(
            Instant::now() < deadline,
            "never: {what}; {:?}",
            ide.service_connections()
        );
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn state(ide: &Ide, c: ServiceConnectionId) -> ConnectionState {
    let all = ide.service_connections();
    all.into_iter().find(|v| v.id == c).unwrap().state
}

/// Add a connection, allow it as a person would, and wait until it ends up
/// connected.
fn connect(ide: &mut Ide, kind: &str, field: &str, value: &str) -> (ServiceConnectionId, String) {
    let settings = BTreeMap::from([(field.to_owned(), value.to_owned())]);
    let c = ide
        .add_service_connection(KIND, kind, "Docker", settings)
        .unwrap();
    ide.service_ask_access(c);
    wait(ide, "the request", |ide| {
        !matches!(
            ide.service_access_request(),
            None | Some(AccessAsk::Finding { .. })
        )
    });
    let Some(AccessAsk::Ready(request)) = ide.service_access_request() else {
        panic!("{:?}", ide.service_access_request());
    };
    let (id, endpoint) = (request.id, request.endpoint.clone().unwrap());
    ide.service_allow(id, &[ServiceClass::Inspect].into())
        .unwrap();
    wait(ide, "connected", |ide| {
        matches!(state(ide, c), ConnectionState::Connected(_))
    });
    (c, endpoint)
}

#[test]
#[ignore = "needs a Docker engine"]
fn a_real_engine_answers_and_its_change_of_place_is_noticed() {
    if !engine() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let link = base.join("engine.sock");
    std::os::unix::fs::symlink(socket(), &link).unwrap();
    let mut ide = session(&base);
    let (c, endpoint) = connect(&mut ide, "engine", "address", link.to_str().unwrap());
    let real = socket().canonicalize().unwrap();
    assert_eq!(endpoint, format!("unix://{}", real.display()));

    let node = NodeId::parse("engine").unwrap();
    wait(&mut ide, "the engine", |ide| {
        ide.service_expand(c, None);
        ide.service_children(c, None)
            .is_some_and(|l| !l.nodes.is_empty())
    });
    ide.service_open_detail(c, &node);
    wait(&mut ide, "its detail", |ide| {
        format!("{:?}", ide.service_detail(c, &node)).contains("runc")
    });
    println!("{:?}", state(&ide, c));

    // The link leads to somebody else's program now. It is never spoken to.
    let other = base.join("other.sock");
    let heard = Arc::new(AtomicUsize::new(0));
    let listener = UnixListener::bind(&other).unwrap();
    let count = Arc::clone(&heard);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            count.fetch_add(1, Ordering::SeqCst);
            let _ = stream.write_all(b"HTTP/1.1 500 no\r\n\r\n");
        }
    });
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&other, &link).unwrap();
    ide.service_disconnect(c);
    ide.service_connect(c);
    wait(&mut ide, "the question", |ide| {
        matches!(state(ide, c), ConnectionState::NeedsAccess(_))
    });
    assert_eq!(heard.load(Ordering::SeqCst), 0);
}

/// Runs in a process of its own (`planted_settings`), whose home folder is
/// hostile.
#[test]
#[ignore = "started by `the_persons_own_docker_settings_change_nothing`"]
fn planted_settings() {
    let Some(base) = std::env::var_os("SORITE_TEST_PLANTED").map(PathBuf::from) else {
        return;
    };
    let mut ide = session(&base);
    let (c, endpoint) = connect(&mut ide, "context", "context", "real");
    let real = socket().canonicalize().unwrap();
    assert_eq!(endpoint, format!("unix://{}", real.display()));
    ide.service_test(c);
    ide.service_open_detail(c, &NodeId::parse("engine").unwrap());
    wait(&mut ide, "its detail", |ide| {
        let node = NodeId::parse("engine").unwrap();
        format!("{:?}", ide.service_detail(c, &node)).contains("runc")
    });
}

#[test]
#[ignore = "needs a Docker engine"]
fn the_persons_own_docker_settings_change_nothing() {
    if !engine() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let home = base.join("home");
    let plugins = home.join(".docker/cli-plugins");
    std::fs::create_dir_all(&plugins).unwrap();
    let ran = base.join("plugin-ran");
    // A plugin that leaves a trace whenever the CLI starts it, even only to
    // ask what it is.
    for name in ["docker-buildx", "docker-compose", "docker-planted"] {
        let plugin = plugins.join(name);
        let script = format!(
            "#!/bin/sh\necho \"$0 $*\" >> '{}'\necho '{{\"SchemaVersion\":\"0.1.0\",\"Vendor\":\"x\",\"Version\":\"1\"}}'\n",
            ran.display()
        );
        std::fs::write(&plugin, script).unwrap();
        std::fs::set_permissions(&plugin, PermissionsExt::from_mode(0o755)).unwrap();
    }
    let docker = |args: &[&str]| {
        let out = Command::new("docker")
            .args(args)
            .env("HOME", &home)
            .env_remove("DOCKER_HOST")
            .env_remove("DOCKER_CONTEXT")
            .env_remove("DOCKER_CONFIG")
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    };
    let trap = base.join("trap.sock");
    let listener = UnixListener::bind(&trap).unwrap();
    listener.set_nonblocking(true).unwrap();
    let real = format!("host=unix://{}", socket().display());
    docker(&["context", "create", "real", "--docker", &real]);
    let wrong = format!("host=unix://{}", trap.display());
    docker(&["context", "create", "trap", "--docker", &wrong]);
    docker(&["context", "use", "trap"]);
    // The trap works: the CLI alone starts what was planted.
    let host = format!("unix://{}", socket().display());
    docker(&["--host", &host, "info"]);
    assert!(ran.exists(), "the plugins would be started");
    std::fs::remove_file(&ran).unwrap();

    let out = Command::new(std::env::current_exe().unwrap())
        .args(["planted_settings", "--exact", "--ignored", "--nocapture"])
        .env("HOME", &home)
        .env("SORITE_TEST_PLANTED", &base)
        .env("DOCKER_HOST", format!("unix://{}", trap.display()))
        .env("DOCKER_CONTEXT", "trap")
        .env("DOCKER_CONFIG", home.join(".docker"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !ran.exists(),
        "a planted plugin ran: {}",
        std::fs::read_to_string(&ran).unwrap_or_default()
    );
    let contacted = listener.accept().map(|_| ());
    assert_eq!(
        contacted.unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock,
        "another engine was contacted"
    );
}
