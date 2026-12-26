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

/// `docker` outside Sorite, as a person uses it in a terminal.
fn docker(args: &[&str]) -> String {
    let out = Command::new("docker")
        .args(["--host", &format!("unix://{}", socket().display())])
        .args(args)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{args:?}: {said}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// What a test made is gone with it, whatever happened. Every container
/// has the test's own label.
struct Made(String);

impl Made {
    fn new(name: &str) -> Self {
        let made = Self(format!("sorite-test-{name}-{}", std::process::id()));
        made.remove();
        made
    }

    fn label(&self) -> String {
        format!("sorite.test={}", self.0)
    }

    /// An image with one program that waits, made without a registry.
    fn image(&self, base: &Path) -> String {
        let root = base.join("root");
        std::fs::create_dir(&root).unwrap();
        let source = base.join("wait.c");
        std::fs::write(
            &source,
            "#include <signal.h>\n#include <unistd.h>\nvoid end(int s) { _exit(3); }\nint main(void) { signal(15, end); for (;;) pause(); }\n",
        )
        .unwrap();
        let built = Command::new("cc")
            .args(["-static", "-o"])
            .arg(root.join("wait"))
            .arg(&source)
            .status();
        assert!(built.unwrap().success());
        let tar = base.join("root.tar");
        let packed = Command::new("tar")
            .args(["-C", root.to_str().unwrap(), "-cf", tar.to_str().unwrap()])
            .arg("wait")
            .status();
        assert!(packed.unwrap().success());
        let name = format!("{}:1", self.0);
        docker(&["image", "import", tar.to_str().unwrap(), &name]);
        name
    }

    fn remove(&self) {
        let label = format!("label={}", self.label());
        let ids = docker(&["container", "ls", "-aq", "--filter", &label]);
        for some in ids.lines().collect::<Vec<_>>().chunks(200) {
            docker(&[&["container", "rm", "--force"], some].concat());
        }
        let volumes = docker(&["volume", "ls", "-q", "--filter", &label]);
        for volume in volumes.lines() {
            docker(&["volume", "rm", volume]);
        }
        let name = format!("reference={}", self.0);
        for image in docker(&["image", "ls", "-q", "--filter", &name]).lines() {
            docker(&["image", "rm", "--force", image]);
        }
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        self.remove();
    }
}

/// The rows under `parent` that hold `text`, as `label status`.
fn rows(ide: &mut Ide, c: ServiceConnectionId, parent: &str, text: &str) -> Vec<String> {
    let parent = NodeId::parse(parent).unwrap();
    ide.service_expand(c, None);
    ide.service_expand(c, Some(&parent));
    let list = ide.service_children(c, Some(&parent));
    let nodes = list.map(|l| l.nodes.clone()).unwrap_or_default();
    nodes
        .iter()
        .filter(|n| n.label.contains(text))
        .map(|n| {
            let status = n.status.as_ref().map(|s| s.label.as_str());
            format!("{} {}", n.label, status.unwrap_or_default())
                .trim()
                .to_owned()
        })
        .collect()
}

/// DS-008: what somebody does in a terminal appears by itself.
#[test]
#[ignore = "needs a Docker engine"]
fn what_happens_outside_sorite_appears_in_the_tree() {
    if !engine() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let made = Made::new("live");
    let image = made.image(&base);
    let (name, label) = (made.0.clone(), made.label());
    let mut ide = session(&base);
    let (c, _) = connect(
        &mut ide,
        "engine",
        "address",
        &format!("unix://{}", socket().display()),
    );
    // Lists are followed from here on.
    wait(&mut ide, "the images", |ide| {
        rows(ide, c, "images", &name) == [image.clone()]
    });
    wait(&mut ide, "an empty list", |ide| {
        rows(ide, c, "containers", &name);
        ide.service_children(c, Some(&NodeId::parse("containers").unwrap()))
            .is_some_and(|l| !l.loading && l.total.is_some())
    });

    let project = format!("com.docker.compose.project={name}");
    let id = docker(&[
        "container",
        "create",
        "--network=none",
        "--name",
        &format!("{name}-web"),
        "--label",
        &label,
        "--label",
        &project,
        "--label",
        "com.docker.compose.service=web",
        &image,
        "/wait",
    ]);
    let mut shows = |what: &str, parent: &str, text: &str, want: &[&str]| {
        let since = Instant::now();
        wait(&mut ide, what, |ide| rows(ide, c, parent, text) == want);
        println!("{what}: shown after {:?}", since.elapsed());
    };
    shows(
        "created",
        "containers",
        &name,
        &[&format!("{name}-web Created")],
    );
    docker(&["container", "start", &id]);
    shows(
        "started",
        "containers",
        &name,
        &[&format!("{name}-web Running")],
    );
    shows(
        "its project",
        "projects",
        &name,
        &[&format!("{name} Running")],
    );
    shows("its service", &format!("p:{name}"), "", &["web Running"]);
    docker(&["container", "pause", &id]);
    shows(
        "paused",
        "containers",
        &name,
        &[&format!("{name}-web Paused")],
    );
    docker(&["container", "unpause", &id]);
    docker(&["container", "rename", &id, &format!("{name}-api")]);
    docker(&["container", "stop", &id]);
    shows(
        "renamed and stopped",
        "containers",
        &name,
        &[&format!("{name}-api Exited (3)")],
    );
    let volume = format!("{name}-data");
    docker(&["volume", "create", "--label", &label, &volume]);
    shows("a volume", "volumes", &name, &[&volume]);
    let second = format!("{name}:2");
    docker(&["image", "tag", &image, &second]);
    shows("another name", "images", &name, &[&image, &second]);
    docker(&["container", "rm", &id]);
    shows("removed", "containers", &name, &[]);
    shows("its project too", "projects", &name, &[]);
}

/// A restart of the engine, where the machine lets the test do that:
/// `SORITE_TEST_DOCKER_RESTART` is a program that restarts it.
#[test]
#[ignore = "needs a Docker engine it may restart"]
fn a_restarted_engine_is_followed_again() {
    let Some(restart) = std::env::var_os("SORITE_TEST_DOCKER_RESTART") else {
        eprintln!("skipped: no way to restart the engine");
        return;
    };
    if !engine() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let made = Made::new("restart");
    let (name, label) = (made.0.clone(), made.label());
    let volume = |end: &str| {
        let volume = format!("{name}-{end}");
        docker(&["volume", "create", "--label", &label, &volume]);
        volume
    };
    let one = volume("1");
    let mut ide = session(&base);
    let address = format!("unix://{}", socket().display());
    let (c, _) = connect(&mut ide, "engine", "address", &address);
    wait(&mut ide, "one volume", |ide| {
        rows(ide, c, "volumes", &name) == [one.clone()]
    });
    assert!(Command::new(restart).status().unwrap().success());
    // Made before Sorite looks again, and one more once it follows.
    let two = volume("2");
    wait(&mut ide, "both", |ide| {
        rows(ide, c, "volumes", &name) == [one.clone(), two.clone()]
    });
    let three = volume("3");
    wait(&mut ide, "all three", |ide| {
        rows(ide, c, "volumes", &name) == [one.clone(), two.clone(), three.clone()]
    });
}

/// Many containers: `SORITE_TEST_DOCKER_MANY` says how many, 60 without.
#[test]
#[ignore = "needs a Docker engine"]
fn many_containers_are_read_in_pages() {
    if !engine() {
        return;
    }
    let many: usize = std::env::var("SORITE_TEST_DOCKER_MANY")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(60);
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let made = Made::new("many");
    let image = made.image(&base);
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= many {
                        return;
                    }
                    let name = format!("{}-{i:05}", made.0);
                    let label = made.label();
                    docker(&[
                        "container",
                        "create",
                        "--network=none",
                        "--name",
                        &name,
                        "--label",
                        &label,
                        &image,
                        "/wait",
                    ]);
                }
            });
        }
    });
    let mut ide = session(&base);
    let address = format!("unix://{}", socket().display());
    let (c, _) = connect(&mut ide, "engine", "address", &address);
    let parent = NodeId::parse("containers").unwrap();
    let begin = Instant::now();
    let (mut first, mut longest) = (None, Duration::ZERO);
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let step = Instant::now();
        ide.poll(step);
        ide.service_expand(c, None);
        ide.service_expand(c, Some(&parent));
        ide.service_more(c, Some(&parent));
        let list = ide.service_children(c, Some(&parent));
        let read = list.map_or(0, |l| l.nodes.len());
        let done = list.is_some_and(|l| !l.loading && !l.more && read >= many);
        longest = longest.max(step.elapsed());
        if read > 0 && first.is_none() {
            first = Some(begin.elapsed());
        }
        if done {
            break;
        }
        assert!(Instant::now() < deadline, "{read} of {many}");
        std::thread::sleep(Duration::from_millis(1));
    }
    println!(
        "{many} containers: first page after {:?}, all after {:?}, the session was busy for at most {longest:?} at a time",
        first.unwrap(),
        begin.elapsed()
    );
    // The filter looks at all of them, also those nobody read.
    let last = format!("{}-{:05}", made.0, many - 1);
    let filter = ide_core::contracts::ServiceFilter {
        text: last.clone(),
        ..Default::default()
    };
    ide.service_filter(c, filter);
    wait(&mut ide, "the last one", |ide| {
        rows(ide, c, "containers", "") == [format!("{last} Created")]
    });
}
