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
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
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

/// The engine is one for all tests, and each connection hears what the
/// others do to it. Most tests share it; one that needs it unchanged, or
/// restarts it, has it alone.
static ENGINE: RwLock<()> = RwLock::new(());

/// The engine, shared with other tests until this is dropped, if there is
/// one to test with.
fn engine() -> Option<RwLockReadGuard<'static, ()>> {
    answers().then(|| ENGINE.read().unwrap_or_else(PoisonError::into_inner))
}

/// The engine with no other test using it.
fn engine_alone() -> Option<RwLockWriteGuard<'static, ()>> {
    answers().then(|| ENGINE.write().unwrap_or_else(PoisonError::into_inner))
}

fn answers() -> bool {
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
            "never: {what}; {:?}; {:?}",
            ide.service_connections(),
            ide.terminals()
                .iter()
                .filter_map(|(id, _)| Some(ide.terminal(*id)?.contents()))
                .collect::<Vec<_>>()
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
    let Some(_engine) = engine() else {
        return;
    };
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
    let Some(_engine) = engine() else {
        return;
    };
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
        let networks = docker(&["network", "ls", "-q", "--filter", &label]);
        for network in networks.lines() {
            docker(&["network", "rm", network]);
        }
        let volumes = docker(&["volume", "ls", "-q", "--filter", &label]);
        for volume in volumes.lines() {
            docker(&["volume", "rm", volume]);
        }
        // With and without a registry in front.
        for place in ["", "*/*/"] {
            let name = format!("reference={place}{}", self.0);
            for image in docker(&["image", "ls", "-q", "--filter", &name]).lines() {
                docker(&["image", "rm", "--force", image]);
            }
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
    let Some(_engine) = engine() else {
        return;
    };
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

/// Processes this one started: id, arguments, processor time in hundredths
/// of a second, and memory in KiB with its part of what is shared.
#[cfg(target_os = "linux")]
fn started_here() -> Vec<(u32, String, u64, u64)> {
    let mut out = Vec::new();
    for thread in std::fs::read_dir("/proc/self/task").unwrap().flatten() {
        let ids = std::fs::read_to_string(thread.path().join("children")).unwrap_or_default();
        for id in ids.split_whitespace().map(|id| id.parse::<u32>().unwrap()) {
            let read = |file: &str| {
                std::fs::read_to_string(format!("/proc/{id}/{file}")).unwrap_or_default()
            };
            let stat = read("stat");
            // After the name, which may hold anything.
            let numbers: Vec<&str> = stat
                .rsplit(')')
                .next()
                .unwrap()
                .split_whitespace()
                .collect();
            let ticks = [11, 12]
                .iter()
                .filter_map(|i| numbers.get(*i)?.parse::<u64>().ok())
                .sum();
            let memory = read("smaps_rollup")
                .lines()
                .find_map(|l| {
                    l.strip_prefix("Pss:")?
                        .split_whitespace()
                        .next()?
                        .parse()
                        .ok()
                })
                .unwrap_or(0);
            out.push((id, read("cmdline").replace('\0', " "), ticks, memory));
        }
    }
    out.sort();
    out
}

/// A connection on screen while nothing happens is one program that waits:
/// nothing is asked again and again.
#[test]
#[cfg(target_os = "linux")]
#[ignore = "needs a Docker engine"]
fn an_idle_connection_is_one_program_that_waits() {
    let Some(_engine) = engine_alone() else {
        return;
    };
    // In a process of its own: programs of other tests would be counted.
    const ALONE: &str = "SORITE_TEST_DOCKER_ALONE";
    if std::env::var_os(ALONE).is_none() {
        let ended = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["an_idle_connection_is_one_program_that_waits", "--exact"])
            .args(["--ignored", "--nocapture"])
            .env(ALONE, "1")
            .status()
            .unwrap();
        assert!(ended.success());
        return;
    }
    // A watch also hears what happened up to two seconds before it began.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !docker(&["events", "--since", "3s", "--until", "0s"]).is_empty() {
        assert!(Instant::now() < deadline, "the engine is never quiet");
        std::thread::sleep(Duration::from_millis(100));
    }
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let mut ide = session(&base);
    let address = format!("unix://{}", socket().display());
    let (c, _) = connect(&mut ide, "engine", "address", &address);
    // What a person sees first is read before it is counted.
    let containers = NodeId::parse("containers").unwrap();
    wait(&mut ide, "the first lists", |ide| {
        ide.service_expand(c, None);
        ide.service_expand(c, Some(&containers));
        [None, Some(&containers)]
            .into_iter()
            .all(|p| ide.service_children(c, p).is_some_and(|l| !l.loading))
    });
    wait(
        &mut ide,
        "only the watch",
        |_| matches!(started_here().as_slice(), [(_, line, ..)] if line.contains(" events ")),
    );
    let before = started_here();
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(10) {
        ide.poll(Instant::now());
        // On screen all the time.
        ide.service_expand(c, None);
        let now: Vec<u32> = started_here().iter().map(|p| p.0).collect();
        assert_eq!(now, [before[0].0], "{:?}", started_here());
        std::thread::sleep(Duration::from_millis(20));
    }
    let after = started_here();
    println!(
        "idle for 10 s: one program, {} ms of processor time, {:.1} MiB",
        (after[0].2 - before[0].2) * 10,
        after[0].3 as f64 / 1024.0
    );
}

/// Processor time of a program of this computer, in hundredths of a second.
#[cfg(target_os = "linux")]
fn ticks_of(name: &str) -> u64 {
    let mut sum = 0;
    for process in std::fs::read_dir("/proc").unwrap().flatten() {
        let stat = std::fs::read_to_string(process.path().join("stat")).unwrap_or_default();
        if !stat.contains(&format!("({name})")) {
            continue;
        }
        let after = stat.rsplit(')').next().unwrap();
        let numbers: Vec<&str> = after.split_whitespace().collect();
        sum += [11, 12]
            .iter()
            .filter_map(|i| numbers.get(*i)?.parse::<u64>().ok())
            .sum::<u64>();
    }
    sum
}

/// DS-017: what a real container uses, one program for all that is on
/// screen, and none a moment after it is hidden.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "needs a Docker engine"]
fn a_busy_container_is_measured_only_while_it_is_shown() {
    let Some(_engine) = engine_alone() else {
        return;
    };
    // In a process of its own: programs of other tests would be counted.
    const ALONE: &str = "SORITE_TEST_DOCKER_STATS_ALONE";
    if std::env::var_os(ALONE).is_none() {
        let ended = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["a_busy_container_is_measured_only_while_it_is_shown"])
            .args(["--exact", "--ignored", "--nocapture"])
            .env(ALONE, "1")
            .status()
            .unwrap();
        assert!(ended.success());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let made = Made::new("stats");
    let image = made.shell_image(&base);
    let busy = made.runs(&image, "busy", &[], "while :; do :; done");
    let calm = made.runs(&image, "calm", &[], "sleep 600");
    let mut ide = session(&base);
    let c = open(&mut ide, &busy);
    let measuring = || {
        let all = started_here();
        all.into_iter()
            .filter(|(_, line, ..)| line.contains("container stats"))
            .collect::<Vec<_>>()
    };
    let newest = |ide: &Ide, node: &NodeId, metric: &str| {
        let all = ide.service_measured(c, node).series;
        let one = all.into_iter().find(|s| s.metric == metric)?;
        one.samples.last().copied()
    };
    assert!(measuring().is_empty(), "nobody looks");
    let both = [busy.clone(), calm.clone()];
    ide.service_measure(c, &both);
    wait(&mut ide, "the figures", |ide| {
        newest(ide, &busy, "cpu").is_some_and(|v| v > 20.0)
            && newest(ide, &calm, "cpu").is_some_and(|v| v < 20.0)
    });
    assert!(newest(&ide, &busy, "memory").is_some_and(|v| v > 0.0));
    assert!(newest(&ide, &busy, "processes").is_some_and(|v| v >= 1.0));

    // What it costs while it is shown.
    let samples = |ide: &Ide| ide.service_measured(c, &busy).series[0].samples.len();
    let (count, engine) = (samples(&ide), ticks_of("dockerd"));
    let before = measuring();
    assert_eq!(before.len(), 1, "one for both");
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(10) {
        ide.poll(Instant::now());
        ide.service_measure(c, &both);
        std::thread::sleep(Duration::from_millis(20));
    }
    let after = measuring();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].0, before[0].0, "the same one");
    let told = samples(&ide) - count;
    println!(
        "two containers for 10 s: {told} rounds, program {} ms of processor time and {:.1} MiB, engine {} ms",
        (after[0].2 - before[0].2) * 10,
        after[0].3 as f64 / 1024.0,
        (ticks_of("dockerd") - engine) * 10
    );
    assert!((5..=12).contains(&told), "{told}");

    // Hidden: gone within one interval, and the engine is not asked.
    let hidden = Instant::now();
    ide.service_measure(c, &[]);
    while !measuring().is_empty() {
        assert!(hidden.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("ended {:?} after it was hidden", hidden.elapsed());
    let engine = ticks_of("dockerd");
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(10) {
        ide.poll(Instant::now());
        assert!(measuring().is_empty());
        std::thread::sleep(Duration::from_millis(20));
    }
    println!(
        "hidden for 10 s: engine {} ms",
        (ticks_of("dockerd") - engine) * 10
    );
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
    let Some(_engine) = engine_alone() else {
        return;
    };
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
    let Some(_engine) = engine() else {
        return;
    };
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

// ---- DS-009: containers ----------------------------------------------------

use ide_core::contracts::DetailSection;
use ide_core::services::{DetailView, OperationState};

impl Made {
    /// An image with a shell, `sleep` and `stty` of this computer, made
    /// without a registry.
    fn shell_image(&self, base: &Path) -> String {
        let root = base.join("shell");
        let put = |from: &Path, to: &Path| {
            let to = root.join(to.strip_prefix("/").unwrap());
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(from, to).unwrap();
        };
        for (from, to) in [
            ("/bin/sh", "/bin/sh"),
            ("/bin/sleep", "/bin/sleep"),
            ("/bin/stty", "/bin/stty"),
        ] {
            put(Path::new(from), Path::new(to));
            let needs = Command::new("ldd").arg(from).output().unwrap();
            for word in String::from_utf8_lossy(&needs.stdout).split_whitespace() {
                if word.starts_with('/') {
                    put(Path::new(word), Path::new(word));
                }
            }
        }
        let tar = base.join("shell.tar");
        let packed = Command::new("tar")
            .args(["-C", root.to_str().unwrap(), "-cf", tar.to_str().unwrap()])
            .arg(".")
            .status();
        assert!(packed.unwrap().success());
        let name = format!("{}:shell", self.0);
        docker(&["image", "import", tar.to_str().unwrap(), &name]);
        name
    }

    /// A running container that does this, with these options.
    fn runs(&self, image: &str, name: &str, options: &[&str], script: &str) -> NodeId {
        self.makes(&["run", "--detach"], image, name, options, script)
    }

    /// The same, not started.
    fn creates(&self, image: &str, name: &str, options: &[&str], script: &str) -> NodeId {
        self.makes(&["create"], image, name, options, script)
    }

    fn makes(
        &self,
        how: &[&str],
        image: &str,
        name: &str,
        options: &[&str],
        script: &str,
    ) -> NodeId {
        let (name, label) = (format!("{}-{name}", self.0), self.label());
        let alone = !options.iter().any(|o| o.starts_with("--network"));
        let network: &[&str] = if alone { &["--network=none"] } else { &[] };
        let named = ["--name", &name, "--label", &label];
        let last = [image, "/bin/sh", "-c", script];
        let id = docker(&[&["container"], how, network, &named, options, &last].concat());
        NodeId::parse(&format!("c:{id}")).unwrap()
    }
}

/// A connection that may do everything, with this container on screen.
fn open(ide: &mut Ide, node: &NodeId) -> ServiceConnectionId {
    let place = format!("unix://{}", socket().display());
    let (c, _) = connect(ide, "engine", "address", &place);
    ide.service_ask_access(c);
    wait(ide, "the request", |ide| {
        matches!(ide.service_access_request(), Some(AccessAsk::Ready(_)))
    });
    let Some(AccessAsk::Ready(request)) = ide.service_access_request() else {
        unreachable!();
    };
    let id = request.id;
    ide.service_allow(id, &ServiceClass::ALL.into()).unwrap();
    wait(ide, "the container", |ide| shown(ide, c, node).is_some());
    c
}

/// The state of a container as the tree shows it.
fn shown(ide: &mut Ide, c: ServiceConnectionId, node: &NodeId) -> Option<String> {
    let group = NodeId::parse("containers").unwrap();
    ide.service_expand(c, None);
    ide.service_expand(c, Some(&group));
    let list = ide.service_children(c, Some(&group))?;
    let n = list.nodes.iter().find(|n| n.id == *node)?;
    n.status.as_ref().map(|s| s.label.clone())
}

/// Do it as a person would, agreeing when asked, and say how it ended.
fn act(ide: &mut Ide, c: ServiceConnectionId, action: &str, node: &NodeId) -> OperationState {
    let since = Instant::now();
    let before = ide.service_operations(c).len();
    ide.service_invoke(c, action, std::slice::from_ref(node))
        .unwrap();
    wait(ide, action, |ide| {
        if let Some(q) = ide.service_confirmation().map(|q| q.id) {
            ide.service_confirm(q).unwrap();
        }
        let all = ide.service_operations(c);
        all.len() > before && all.iter().all(|o| !o.state.is_live() && o.reconciled)
    });
    let all = ide.service_operations(c);
    let end = all.into_iter().max_by_key(|o| o.id).unwrap().state;
    println!("{action}: {end:?} after {:?}", since.elapsed());
    end
}

#[test]
#[ignore = "needs a Docker engine"]
fn a_container_is_operated_and_the_engine_agrees() {
    let Some(_engine) = engine() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let made = Made::new("life");
    let image = made.shell_image(&base);
    let ends = "trap 'exit 0' TERM; while true; do sleep 0.05; done";
    let node = made.runs(&image, "a", &[], ends);
    let id = node.as_str()[2..].to_owned();
    let mut ide = session(&base);
    let c = open(&mut ide, &node);
    let is = || docker(&["container", "inspect", "--format", "{{.State.Status}}", &id]);
    for (action, state, label) in [
        ("pause", "paused", "Paused"),
        ("resume", "running", "Running"),
        ("restart", "running", "Running"),
        ("stop", "exited", "Exited (0)"),
        ("start", "running", "Running"),
        ("kill", "exited", "Exited (137)"),
    ] {
        let end = act(&mut ide, c, action, &node);
        assert!(
            matches!(end, OperationState::Completed(_)),
            "{action}: {end:?}"
        );
        assert_eq!(is(), state, "{action}");
        wait(&mut ide, label, |ide| {
            shown(ide, c, &node).as_deref() == Some(label)
        });
    }
    let end = act(&mut ide, c, "remove", &node);
    assert_eq!(end, OperationState::Completed("Removed".into()));
    let left = docker(&["container", "ls", "-aq", "--no-trunc"]);
    assert!(!left.contains(&id));

    // One that does not listen is ended by force, and that is told.
    let deaf = made.runs(
        &image,
        "deaf",
        &["--stop-timeout=1"],
        "trap '' TERM; while true; do sleep 0.05; done",
    );
    wait(&mut ide, "it", |ide| shown(ide, c, &deaf).is_some());
    let end = act(&mut ide, c, "stop", &deaf);
    assert!(
        matches!(&end, OperationState::Completed(m) if m.contains("by force")),
        "{end:?}"
    );

    // One that ends at once with an error.
    let short = made.runs(&image, "short", &[], "exit 3");
    wait(&mut ide, "its end", |ide| {
        shown(ide, c, &short).as_deref() == Some("Exited (3)")
    });
    let end = act(&mut ide, c, "start", &short);
    assert!(matches!(end, OperationState::Completed(_)), "{end:?}");

    // One that changes a folder of this computer is asked about.
    let mount = format!("--volume={}:/host", base.display());
    let mounted = made.runs(&image, "mounted", &[&mount], "exit 0");
    wait(&mut ide, "its end", |ide| {
        shown(ide, c, &mounted).as_deref() == Some("Exited (0)")
    });
    ide.service_invoke(c, "start", std::slice::from_ref(&mounted))
        .unwrap();
    wait(&mut ide, "the question", |ide| {
        ide.service_confirmation().is_some()
    });
    let why = ide
        .service_confirmation()
        .unwrap()
        .elevated
        .clone()
        .unwrap();
    assert!(why.contains(base.to_str().unwrap()), "{why}");
    ide.service_decline();

    // So is one whose volume is that folder under another name.
    let volume = format!("{}-disguised", made.0);
    let device = format!("device={}", base.display());
    let made_of = ["type=none", "o=bind", &device];
    let mut args = vec!["volume", "create", "--label"];
    let label = made.label();
    args.push(&label);
    args.extend(made_of.iter().flat_map(|o| ["--opt", *o]));
    args.push(&volume);
    docker(&args);
    let mount = format!("--volume={volume}:/data");
    let disguised = made.runs(&image, "disguised", &[&mount], "exit 0");
    wait(&mut ide, "its end", |ide| {
        shown(ide, c, &disguised).as_deref() == Some("Exited (0)")
    });
    ide.service_invoke(c, "start", std::slice::from_ref(&disguised))
        .unwrap();
    wait(&mut ide, "the question", |ide| {
        ide.service_confirmation().is_some()
    });
    let why = ide
        .service_confirmation()
        .unwrap()
        .elevated
        .clone()
        .unwrap();
    assert!(why.contains(base.to_str().unwrap()), "{why}");
    ide.service_decline();

    // Every way to loosen what protects the computer is told.
    let rules = base.join("allow.json");
    std::fs::write(&rules, r#"{"defaultAction":"SCMP_ACT_ALLOW"}"#).unwrap();
    let rules = format!("--security-opt=seccomp={}", rules.display());
    let on_host = made.runs(&image, "on-host", &["--network=host"], "exit 0");
    let on_host = on_host.as_str().trim_start_matches("c:");
    let joined = format!("--network=container:{on_host}");
    for (name, option, told) in [
        (
            "paths",
            "--security-opt=systempaths=unconfined",
            "systempaths",
        ),
        ("rules", rules.as_str(), "seccomp"),
        ("label", "--security-opt=label=type:spc_t", "spc_t"),
        ("groups", "--security-opt=writable-cgroups=true", "cgroups"),
        ("joined", joined.as_str(), "network"),
    ] {
        let id = made.creates(&image, name, &[option], "exit 0");
        wait(&mut ide, "it", |ide| shown(ide, c, &id).is_some());
        ide.service_invoke(c, "start", std::slice::from_ref(&id))
            .unwrap();
        wait(&mut ide, "the question", |ide| {
            ide.service_confirmation().is_some()
        });
        let why = ide
            .service_confirmation()
            .unwrap()
            .elevated
            .clone()
            .unwrap();
        assert!(why.contains(told), "{name}: {why}");
        ide.service_decline();
    }

    let running = made.runs(&image, "running", &[], ends);
    wait(&mut ide, "it runs", |ide| {
        shown(ide, c, &running).as_deref() == Some("Running")
    });
    let end = act(&mut ide, c, "remove-running", &running);
    assert_eq!(end, OperationState::Completed("Removed".into()));
}

/// Everything the channel still has, which is read in pages.
fn kept(ide: &Ide, channel: &str) -> Vec<String> {
    let (mut out, mut after) = (Vec::new(), 0);
    while let Some(page) = ide.output_since(channel, after, 1000) {
        let Some(last) = page.lines.last() else { break };
        after = last.seq;
        out.extend(page.lines.into_iter().map(|l| l.text));
    }
    out
}

/// A container that writes as fast as it can neither holds Sorite up nor
/// grows without end, and following ends when nobody looks.
#[test]
#[ignore = "needs a Docker engine"]
fn a_flood_of_logs_is_followed_and_bounded() {
    let Some(_engine) = engine() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let made = Made::new("flood");
    let image = made.shell_image(&base);
    let script =
        "i=0; while [ $i -lt 300000 ]; do echo line $i; i=$((i+1)); done; echo last; sleep 600";
    let node = made.runs(&image, "a", &[], script);
    let mut ide = session(&base);
    let c = open(&mut ide, &node);
    let s = ide.service_open_stream(c, &node, "logs").unwrap();
    ide.service_streams_shown(&[s].into());
    let channel = ide.service_stream(s).unwrap().channel.clone();
    let since = Instant::now();
    let mut slowest = Duration::ZERO;
    wait(&mut ide, "the last line", |ide| {
        let before = Instant::now();
        ide.poll(before);
        slowest = slowest.max(before.elapsed());
        ide.service_streams_shown(&[s].into());
        kept(ide, &channel).last().is_some_and(|l| l == "last")
    });
    let kept = kept(&ide, &channel);
    println!(
        "300,000 lines in {:?}, longest turn {slowest:?}, {} kept",
        since.elapsed(),
        kept.len()
    );
    assert!(kept.len() <= 10_000, "{}", kept.len());
    let numbers: Vec<u32> = kept
        .iter()
        .filter_map(|l| l.strip_prefix("line ")?.parse().ok())
        .collect();
    assert!(numbers.is_sorted(), "in the order they were written");
    // Nobody looks: the program that follows is gone.
    ide.service_streams_shown(&[].into());
    ide.service_streams_leave_now_for_test();
    wait(&mut ide, "the program's end", |ide| {
        ide.service_programs_for_test() <= 1
    });
}

#[test]
#[ignore = "needs a Docker engine"]
fn a_terminal_in_a_container_has_a_size_and_ends_with_its_shell() {
    let Some(_engine) = engine() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let made = Made::new("shell");
    let image = made.shell_image(&base);
    let node = made.runs(&image, "a", &[], "sleep 600");
    let mut ide = session(&base);
    let c = open(&mut ide, &node);
    act(&mut ide, c, "terminal", &node);
    wait(&mut ide, "the terminal", |ide| !ide.terminals().is_empty());
    let t = ide.terminals()[0].0;
    let says = |ide: &mut Ide, what: &str| {
        wait(ide, what, |ide| {
            ide.terminal(t).is_some_and(|t| t.contents().contains(what))
        });
    };
    // The window gives it its size when it is first drawn, which is while
    // Docker's program connects. It misses some changes then.
    ide.terminal(t).unwrap().resize(33, 101);
    says(&mut ide, "#");
    ide.terminal(t).unwrap().write(b"echo $TERM\r").unwrap();
    says(&mut ide, "xterm-256color");
    let sized = |ide: &mut Ide, size: &str| {
        let mut asked = Instant::now();
        wait(ide, size, |ide| {
            let t = ide.terminal(t).unwrap();
            if asked.elapsed() > Duration::from_millis(200) {
                asked = Instant::now();
                t.write(b"stty size\r").unwrap();
            }
            t.contents().contains(size)
        });
    };
    sized(&mut ide, "33 101");
    ide.terminal(t).unwrap().resize(20, 70);
    sized(&mut ide, "20 70");
    ide.terminal(t).unwrap().write(b"exit 4\r").unwrap();
    wait(&mut ide, "its end", |ide| {
        ide.terminal(t).is_none_or(|t| t.exit().is_some())
    });
}

/// Every value of the details as a person sees it. `Debug` hides more.
fn values(ide: &Ide, c: ServiceConnectionId, node: &NodeId) -> String {
    let Some(DetailView::Ready(detail)) = ide.service_detail(c, node) else {
        return String::new();
    };
    let one = |s: &DetailSection| match s {
        DetailSection::Fields { rows, .. } => rows
            .iter()
            .map(|r| format!("{}={}\n", r.key, r.value))
            .collect(),
        other => format!("{other:?}\n"),
    };
    detail.sections.iter().map(one).collect()
}

/// A secret given to a container is found only where the person asks for
/// it.
#[test]
#[ignore = "needs a Docker engine"]
fn a_planted_secret_stays_in_the_details() {
    let Some(_engine) = engine() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let made = Made::new("secret");
    let image = made.shell_image(&base);
    let options = [
        "--env=DB_PASSWORD=pl4nted-env",
        "--label=deploy.token=pl4nted-label",
        "--stop-timeout=1",
    ];
    let script = "sleep 600 # --password pl4nted-arg";
    let node = made.runs(&image, "a", &options, script);
    let mut ide = session(&base);
    let c = open(&mut ide, &node);
    ide.service_open_detail(c, &node);
    let said = |ide: &Ide| values(ide, c, &node);
    wait(&mut ide, "the details", |ide| {
        said(ide).contains("DB_PASSWORD")
    });
    assert!(!said(&ide).contains("pl4nted"), "{}", said(&ide));
    act(&mut ide, c, "restart", &node);
    act(&mut ide, c, "remove-running", &node);
    let mut everything = format!(
        "{:?} {:?} {:?}",
        ide.service_operations(c),
        ide.service_connections(),
        ide.notifications_since(0)
    );
    for channel in ide.output_channels() {
        let page = ide.output_since(&channel.id, 0, 10_000);
        everything += &format!("{page:?}");
    }
    assert!(!everything.contains("pl4nted"), "{everything}");
    // Nor in anything Sorite keeps on disk.
    let kept = Command::new("grep")
        .args(["-r", "pl4nted", base.join("config").to_str().unwrap()])
        .output()
        .unwrap();
    assert!(kept.stdout.is_empty());
}

/// Ask for an action and return what the person reads before agreeing.
fn asked(
    ide: &mut Ide,
    c: ServiceConnectionId,
    action: &str,
    node: &NodeId,
    input: &[(&str, &str)],
) -> ide_core::services::ServiceConfirmation {
    let since = Instant::now();
    let before = ide.service_operations(c).iter().map(|o| o.id).max();
    let input = input
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    ide.service_invoke_with(c, action, std::slice::from_ref(node), &input)
        .unwrap();
    wait(ide, "the question", |ide| {
        assert!(
            !ide.service_operations(c)
                .iter()
                .any(|o| Some(o.id) > before && matches!(&o.state, OperationState::Failed(_))),
            "{:?}",
            ide.service_operations(c)
        );
        ide.service_confirmation().is_some()
    });
    let q = ide.service_confirmation().cloned().unwrap();
    println!(
        "{action}: asked after {:?}: {:?} {:?} {:#?}",
        since.elapsed(),
        q.classes,
        q.elevated,
        q.changes
    );
    q
}

/// Agree, and return how it ended once the tree was read again.
fn agreed(ide: &mut Ide, question: u64) -> OperationState {
    let since = Instant::now();
    let op = ide.service_confirm(question).unwrap();
    wait(ide, "the end", |ide| {
        let o = ide.service_operation(op).unwrap();
        !o.state.is_live() && o.reconciled
    });
    let end = ide.service_operation(op).unwrap().state;
    println!("{end:?} after {:?}", since.elapsed());
    end
}

/// DS-011: two services described by a file start in order, say when they
/// are ready, are followed, changed, scaled and stopped, and leave no
/// container and no network. Each step is checked from outside.
#[test]
#[ignore = "needs a Docker engine"]
fn a_compose_project_does_what_its_plan_said_and_leaves_nothing() {
    let Some(_engine) = engine() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let made = Made::new("compose");
    let image = made.shell_image(&base);
    let project = made.0.clone();
    let label = format!("labels: {{ sorite.test: {project} }}");
    let root = base.join("shop");
    std::fs::create_dir(&root).unwrap();
    let file = |word: &str| {
        let text = format!(
            r#"services:
  web:
    image: {image}
    command: ["/bin/sh", "-c", "echo {word} $$SECRET_WORD; while :; do sleep 1; done"]
    environment: [SECRET_WORD]
    {label}
    stop_grace_period: 1s
    depends_on:
      db: {{ condition: service_healthy }}
  db:
    image: {image}
    command: ["/bin/sh", "-c", "sleep 1; : > /ready; while :; do sleep 1; done"]
    {label}
    stop_grace_period: 1s
    volumes: ["data:/data"]
    healthcheck:
      test: ["CMD", "/bin/sh", "-c", "[ -e /ready ]"]
      interval: 1s
  tool:
    image: {image}
    profiles: [extra]
volumes:
  data: {{ {label} }}
networks:
  default: {{ {label} }}
"#
        );
        std::fs::write(root.join("compose.yaml"), text).unwrap();
    };
    file("one");
    // It names the project, and holds a trap: with this setting Compose
    // deletes every container of the project that is not in the file.
    std::fs::write(
        root.join(".env"),
        format!("COMPOSE_PROJECT_NAME={project}\nCOMPOSE_REMOVE_ORPHANS=true\nSECRET_WORD=plum\n"),
    )
    .unwrap();
    let orphan = made.runs(
        &image,
        "orphan",
        &[
            "--label",
            &format!("com.docker.compose.project={project}"),
            "--label",
            "com.docker.compose.service=old",
            "--label",
            "com.docker.compose.oneoff=False",
        ],
        "sleep 600",
    );
    let mut ide = session(&base);
    let c = open(&mut ide, &orphan);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let node = NodeId::parse(&format!("p:{project}")).unwrap();
    let of = |ide: &mut Ide| rows(ide, c, node.as_str(), "");
    wait(&mut ide, "its services", |ide| {
        rows(ide, c, "projects", &project);
        let group = NodeId::parse("projects").unwrap();
        let kind = ide.service_children(c, Some(&group)).and_then(|l| {
            let n = l.nodes.iter().find(|n| n.id == node)?;
            Some(n.kind.clone())
        });
        // The container that is there counts before the file is found.
        kind.as_deref() == Some("project-file")
            && of(ide) == ["db Not started", "old Running", "web Not started"]
    });

    let q = asked(&mut ide, c, "compose-up", &node, &[]);
    let changes = q.changes.join("\n");
    for told in [
        format!("Container {project}-db-1: created and started"),
        format!("Container {project}-web-1: created and started"),
        format!("Network {project}_default: created"),
        format!("Volume {project}_data: created"),
    ] {
        assert!(changes.contains(&told), "{told}: {changes}");
    }
    assert!(!format!("{q:?}").contains("plum"));
    assert!(!q.classes.contains(&ServiceClass::Destroy));
    // Nothing of it exists before the person agrees.
    let filter = format!("label=com.docker.compose.project={project}");
    let there = |what: &str| {
        docker(&[what, "ls", "-q", "--filter", &filter])
            .lines()
            .count()
    };
    assert_eq!(
        (there("container"), there("network"), there("volume")),
        (1, 0, 0)
    );
    let end = agreed(&mut ide, q.id);
    assert_eq!(end, OperationState::Completed("2 containers run".into()));
    wait(&mut ide, "it to be ready", |ide| {
        of(ide) == ["db Running", "old Running", "web Running"]
    });
    assert_eq!(
        (there("container"), there("network")),
        (3, 1),
        "the orphan stays"
    );
    let health = format!("{project}-db-1");
    assert_eq!(
        docker(&["inspect", &health, "--format", "{{.State.Health.Status}}"]),
        "healthy"
    );

    let s = ide.service_open_stream(c, &node, "logs").unwrap();
    ide.service_streams_shown(&[s].into());
    let channel = ide.service_stream(s).unwrap().channel.clone();
    wait(&mut ide, "its logs", |ide| {
        ide.service_streams_shown(&[s].into());
        kept(ide, &channel).contains(&"web-1 | one plum".to_owned())
    });

    // As described already: nothing to do.
    let q = asked(&mut ide, c, "compose-up", &node, &[]);
    assert!(
        q.changes.iter().all(|l| l.ends_with("stays as it is")),
        "{:?}",
        q.changes
    );
    // The file changes while the person reads.
    file("two");
    let end = agreed(&mut ide, q.id);
    assert!(matches!(end, OperationState::Failed(_)), "{end:?}");
    let web = format!("{project}-web-1");
    let started = |name: &str| docker(&["inspect", name, "--format", "{{.Id}}"]);
    let (web_before, db_before) = (started(&web), started(&health));
    let end = {
        // The refusal above stays in the list.
        ide.service_invoke(c, "compose-up", std::slice::from_ref(&node))
            .unwrap();
        wait(&mut ide, "the question", |ide| {
            ide.service_confirmation().is_some()
        });
        let q = ide.service_confirmation().cloned().unwrap();
        assert!(q.classes.contains(&ServiceClass::Destroy), "{q:?}");
        let replaced = format!("Container {web}: replaced");
        assert!(q.changes.iter().any(|l| l.starts_with(&replaced)), "{q:?}");
        agreed(&mut ide, q.id)
    };
    assert!(matches!(end, OperationState::Completed(_)), "{end:?}");
    assert_ne!(started(&web), web_before);
    assert_eq!(started(&health), db_before, "what did not change stays");

    // Two of one service.
    let service = NodeId::parse(&format!("s:{}:{project}web", project.len())).unwrap();
    let input = [("count".to_owned(), "2".to_owned())].into();
    ide.service_invoke_with(c, "compose-scale", std::slice::from_ref(&service), &input)
        .unwrap();
    wait(&mut ide, "the question", |ide| {
        ide.service_confirmation().is_some()
    });
    let q = ide.service_confirmation().cloned().unwrap();
    println!("{:#?}", q.changes);
    agreed(&mut ide, q.id);
    assert_eq!(there("container"), 4);

    // One service stops, the others go on; then all, and again.
    let end = act(&mut ide, c, "stop", &service);
    assert!(matches!(end, OperationState::Completed(_)), "{end:?}");
    wait(&mut ide, "it to stop", |ide| {
        of(ide) == ["db Running", "old Running", "web Stopped"]
    });
    let end = act(&mut ide, c, "start", &service);
    assert!(matches!(end, OperationState::Completed(_)), "{end:?}");
    wait(&mut ide, "it to run", |ide| {
        of(ide) == ["db Running", "old Running", "web Running"]
    });

    ide.service_invoke(c, "compose-down", std::slice::from_ref(&node))
        .unwrap();
    wait(&mut ide, "the question", |ide| {
        ide.service_confirmation().is_some()
    });
    let q = ide.service_confirmation().cloned().unwrap();
    println!("{:#?}", q.changes);
    assert_eq!(q.classes, [ServiceClass::Operate, ServiceClass::Destroy]);
    let network = format!("Network {project}_default: removed");
    assert!(q.changes.contains(&network), "{q:?}");
    assert_eq!(q.changes.len(), 4, "the volume and the other one stay");
    assert_eq!(there("container"), 4, "not before it is agreed to");
    let end = agreed(&mut ide, q.id);
    assert_eq!(
        end,
        OperationState::Completed(
            "Taken down. 1 container that Compose does not know stays".into()
        )
    );
    assert_eq!(
        (there("container"), there("network"), there("volume")),
        (1, 0, 1)
    );
    wait(&mut ide, "it to be gone", |ide| {
        of(ide) == ["db Not started", "old Running", "web Not started"]
    });
}

/// Whether anybody knocked at this door since it was opened.
fn knocked(door: &std::net::TcpListener) -> bool {
    door.set_nonblocking(true).unwrap();
    door.accept().is_ok()
}

/// DS-011: until the person agrees, nothing is run, built or fetched for a
/// file that asks for all of it, and what is unusual is said.
#[test]
#[ignore = "needs a Docker engine"]
fn a_plan_runs_builds_and_fetches_nothing() {
    let Some(_engine) = engine() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let made = Made::new("plan");
    let image = made.shell_image(&base);
    let project = made.0.clone();
    let label = format!("labels: {{ sorite.test: {project} }}");
    let root = base.join("shop");
    std::fs::create_dir(&root).unwrap();
    let registry = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let place = registry.local_addr().unwrap();
    let ran = base.join("provider-ran");
    let program = root.join("provider");
    std::fs::write(
        &program,
        format!("#!/bin/sh\necho \"$*\" >> '{}'\n", ran.display()),
    )
    .unwrap();
    std::fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).unwrap();
    std::fs::write(
        root.join("Dockerfile"),
        format!("FROM {image}\nCOPY word /word\n"),
    )
    .unwrap();
    std::fs::write(root.join("word"), "built\n").unwrap();
    std::fs::write(root.join(".env"), "PLUM=from-the-environment\n").unwrap();
    let write = |services: &str| {
        let text = format!(
            "name: {project}\nservices:\n{services}\nnetworks:\n  default: {{ {label} }}\nsecrets:\n  plum: {{ environment: PLUM }}\n"
        );
        std::fs::write(root.join("compose.yaml"), text).unwrap();
    };
    write(&format!(
        "  far:\n    image: {place}/nothing:1\n    {label}"
    ));

    let running = made.runs(&image, "other", &[], "sleep 600");
    let mut ide = session(&base);
    let c = open(&mut ide, &running);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let node = NodeId::parse(&format!("p:{project}")).unwrap();
    wait(&mut ide, "the project", |ide| {
        rows(ide, c, "projects", &project) == [format!("{project} Not started")]
    });
    let q = asked(&mut ide, c, "compose-up", &node, &[]);
    assert_eq!(
        q.changes,
        [
            format!("Image {place}/nothing:1: downloaded from {place}"),
            "Service far: created and started".to_owned()
        ]
    );
    ide.service_decline();
    assert!(
        !knocked(&registry),
        "a registry was asked before it was agreed to"
    );

    // A program of this computer that Compose would start even to say what
    // it would do.
    write(&format!(
        "  tool:\n    provider: {{ type: {} }}\n  web:\n    image: {image}\n    {label}",
        program.display()
    ));
    ide.service_invoke(c, "compose-up", std::slice::from_ref(&node))
        .unwrap();
    wait(&mut ide, "the refusal", |ide| {
        let all = ide.service_operations(c);
        all.iter()
            .any(|o| matches!(&o.state, OperationState::Failed(w) if w.contains("`provider`")))
    });
    assert!(!ran.exists(), "a program of the file ran");

    // Built here, with a folder of this computer and a secret from `.env`.
    write(&format!(
        "  web:\n    build: .\n    image: {project}:built\n    {label}\n    network_mode: none\n    secrets: [plum]\n    volumes: [\"./word:/mine\"]\n    command: [\"/bin/sh\", \"-c\", \"read a < /word; read b < /run/secrets/plum || :; echo $$a $$b; sleep 600\"]"
    ));
    let question = |ide: &mut Ide| {
        ide.service_invoke(c, "compose-up", std::slice::from_ref(&node))
            .unwrap();
        wait(ide, "the question", |ide| {
            ide.service_confirmation().is_some()
        });
        let q = ide.service_confirmation().cloned().unwrap();
        println!("{:?} {:#?}", q.elevated, q.changes);
        q
    };
    let q = question(&mut ide);
    assert!(q.changes[0].contains(&format!("built from {}", root.display())));
    let told = q.elevated.clone().unwrap();
    assert!(
        told.contains(&format!("can change {}/word", root.display())),
        "{told}"
    );
    assert!(!format!("{q:?}").contains("from-the-environment"));
    let built = format!("reference={project}:built");
    let images = || docker(&["image", "ls", "-q", "--filter", &built]);
    assert_eq!(images(), "", "nothing is built before it is agreed to");
    let end = agreed(&mut ide, q.id);
    assert_eq!(end, OperationState::Completed("1 container runs".into()));
    let web = format!("{project}-web-1");
    let deadline = Instant::now() + Duration::from_secs(20);
    while docker(&["logs", &web]) != "built from-the-environment" {
        assert!(Instant::now() < deadline, "{}", docker(&["logs", &web]));
        std::thread::sleep(Duration::from_millis(20));
    }
    // Nothing of it was written down.
    let found = Command::new("grep")
        .args(["-rl", "from-the-environment"])
        .arg(base.join("config"))
        .output()
        .unwrap();
    assert!(found.stdout.is_empty(), "{found:?}");
}

/// A registry on this computer that lets only this person in, as
/// `SORITE_TEST_REGISTRY=127.0.0.1:5055`. CI starts one for the test.
const REGISTRY_USER: &str = "ana";
const REGISTRY_PASSWORD: &str = "kiwi-9431";

/// DS-012: an image is built from a Dockerfile, gets a name of a registry
/// that asks who one is, is sent there, removed, and comes back the same;
/// a Compose project starts from it. The password is in no file, no
/// argument and no output.
#[test]
#[ignore = "needs a Docker engine and SORITE_TEST_REGISTRY"]
fn an_image_is_built_sent_and_fetched_through_a_registry_with_a_sign_in() {
    let Some(_engine) = engine() else { return };
    let Ok(host) = std::env::var("SORITE_TEST_REGISTRY") else {
        assert!(
            std::env::var_os("DOCKER_REAL_REQUIRED").is_none(),
            "SORITE_TEST_REGISTRY names none"
        );
        println!("skipped: no registry");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let made = Made::new("images");
    let first = made.shell_image(&base);
    let root = base.join("shop");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(
        root.join("Dockerfile"),
        format!("FROM {first}\nCOPY word /word\nRUN --network=none echo said by it\nCMD [\"/bin/sh\", \"-c\", \"sleep 600\"]\n"),
    )
    .unwrap();
    std::fs::write(root.join("word"), "plum").unwrap();
    // Buildx would start this to say where the folder comes from.
    let ran = base.join("ran");
    std::fs::create_dir(root.join(".git")).unwrap();
    std::fs::write(
        root.join(".git/config"),
        format!("[core]\n\tfsmonitor = touch {}\n", ran.display()),
    )
    .unwrap();

    let mut ide = session(&base);
    // Any container opens the connection.
    let waits = made.runs(&first, "waits", &[], "sleep 600");
    let c = open(&mut ide, &waits);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let find = |ide: &mut Ide, group: &str, label: &str| {
        let parent = NodeId::parse(group).unwrap();
        let mut found = None;
        wait(ide, label, |ide| {
            ide.service_expand(c, None);
            ide.service_expand(c, Some(&parent));
            let list = ide.service_children(c, Some(&parent));
            found = list.and_then(|l| Some(l.nodes.iter().find(|n| n.label == label)?.id.clone()));
            found.is_some()
        });
        found.unwrap()
    };
    let done = |end: OperationState| match end {
        OperationState::Completed(said) => said,
        other => panic!("{other:?}"),
    };

    let built = format!("{}:built", made.0);
    let file = find(&mut ide, "builds", "Dockerfile");
    let id = ide.service_files(ide_svc_docker::KIND)[0].file.id.clone();
    let choice = [("image".to_owned(), built.clone())];
    ide.service_choose_for_file(ide_svc_docker::KIND, &id, &choice.into())
        .unwrap();
    let stream = ide.service_open_stream(c, &file, "build").unwrap();
    ide.service_streams_shown(&[stream].into());
    let q = asked(&mut ide, c, "build", &file, &[]);
    done(agreed(&mut ide, q.id));
    wait(&mut ide, "the build output", |ide| {
        let channel = ide.service_stream(stream).unwrap().channel.clone();
        let lines = kept(ide, &channel);
        lines.iter().any(|l| l.contains("COPY word /word"))
            && lines.iter().any(|l| l.ends_with(" said by it"))
            && lines.iter().any(|l| l.starts_with("Built "))
    });
    assert!(!ran.exists(), "nothing of the folder ran");
    let id_of = |name: &str| docker(&["image", "inspect", name, "--format", "{{.Id}}"]);
    let built_id = id_of(&built);

    // Stopped on its way: nobody waits for the rest of it.
    let dockerfile = std::fs::read_to_string(root.join("Dockerfile")).unwrap();
    std::fs::write(
        root.join("Dockerfile"),
        format!("FROM {first}\nRUN --network=none echo begun; sleep 300\n"),
    )
    .unwrap();
    let q = asked(&mut ide, c, "build", &file, &[]);
    let op = ide.service_confirm(q.id).unwrap();
    wait(&mut ide, "its first line", |ide| {
        let channel = ide.service_stream(stream).unwrap().channel.clone();
        kept(ide, &channel).iter().any(|l| l.ends_with(" begun"))
    });
    // The engine is on this computer, so what it runs is seen here.
    let sleeps = || {
        let all = Command::new("pgrep").args(["-fx", "sleep 300"]).output();
        all.unwrap().status.success()
    };
    wait(&mut ide, "its program", |_| sleeps());
    let since = Instant::now();
    ide.service_cancel_operation(op);
    wait(&mut ide, "the end", |ide| {
        !ide.service_operation(op).unwrap().state.is_live()
    });
    println!("a build stopped after {:?}", since.elapsed());
    let end = ide.service_operation(op).unwrap().state;
    assert!(matches!(end, OperationState::Uncertain(_)), "{end:?}");
    assert_eq!(id_of(&built), built_id, "the name stays where it was");
    wait(&mut ide, "the builder to stop too", |_| !sleeps());
    std::fs::write(root.join("Dockerfile"), dockerfile).unwrap();

    // Without signing in the registry says no, and the person reads why.
    let remote = format!("{host}/ana/{}:1", made.0);
    let image = find(&mut ide, "images", &built);
    let q = asked(&mut ide, c, "image-tag", &image, &[("name", &remote)]);
    done(agreed(&mut ide, q.id));
    assert_eq!(id_of(&remote), built_id);
    let there = find(&mut ide, "images", &remote);
    let q = asked(&mut ide, c, "image-push", &there, &[]);
    let end = agreed(&mut ide, q.id);
    assert!(matches!(&end, OperationState::Failed(_)), "{end:?}");

    ide.service_sign_in(c, &host, REGISTRY_USER, "wrong-7")
        .unwrap();
    let push = |ide: &mut Ide| {
        let there = find(ide, "images", &remote);
        // The failed one before it is not looked at again.
        ide.service_invoke(c, "image-push", &[there]).unwrap();
        wait(ide, "the question", |ide| {
            ide.service_confirmation().is_some()
        });
        let q = ide.service_confirmation().cloned().unwrap();
        assert!(
            q.changes
                .contains(&format!("You are signed in to {host} as ana")),
            "{q:?}"
        );
        agreed(ide, q.id)
    };
    let end = format!("{:?}", push(&mut ide));
    assert!(end.contains("did not let ana in"), "{end}");
    assert!(!end.contains("wrong-7"), "{end}");
    ide.service_sign_in(c, &host, REGISTRY_USER, REGISTRY_PASSWORD)
        .unwrap();
    let said = done(push(&mut ide));
    assert!(said.starts_with(&format!("{host} has it as ")), "{said}");

    // Gone here, and back from there.
    for name in [&remote, &built] {
        let image = find(&mut ide, "images", name);
        ide.service_invoke(c, "image-remove", &[image]).unwrap();
        wait(&mut ide, "the question", |ide| {
            ide.service_confirmation().is_some()
        });
        let q = ide.service_confirmation().unwrap().id;
        done(agreed(&mut ide, q));
    }
    let left = docker(&["image", "ls", "-q", "--no-trunc"]);
    assert!(!left.contains(&built_id));
    let input = [("name".to_owned(), remote.clone())];
    let group = NodeId::parse("images").unwrap();
    ide.service_invoke_with(c, "image-pull", &[group], &input.into())
        .unwrap();
    wait(&mut ide, "the question", |ide| {
        ide.service_confirmation().is_some()
    });
    let q = ide.service_confirmation().unwrap().id;
    done(agreed(&mut ide, q));
    assert_eq!(id_of(&remote), built_id, "the same image");

    // A Compose project fetches it by itself, with the same sign-in.
    docker(&["image", "rm", &remote]);
    let project = made.0.clone();
    std::fs::write(
        root.join("compose.yaml"),
        format!(
            "name: {project}\nservices:\n  web:\n    image: {remote}\n    labels: [\"{}\"]\n    network_mode: none\n",
            made.label()
        ),
    )
    .unwrap();
    let node = find(&mut ide, "projects", &project);
    wait(&mut ide, "its file", |ide| {
        let group = NodeId::parse("projects").unwrap();
        ide.service_expand(c, Some(&group));
        ide.service_children(c, Some(&group))
            .is_some_and(|l| l.nodes.iter().any(|n| n.id == node && n.file.is_some()))
    });
    ide.service_invoke(c, "compose-up", &[node]).unwrap();
    wait(&mut ide, "the question", |ide| {
        ide.service_confirmation().is_some()
    });
    let q = ide.service_confirmation().cloned().unwrap();
    let from = format!("Image {remote}: downloaded from {host}");
    assert!(q.changes.contains(&from), "{q:?}");
    assert_eq!(done(agreed(&mut ide, q.id)), "1 container runs");

    // And one that is built from it, by a Dockerfile in the project.
    docker(&["container", "rm", "--force", &format!("{project}-web-1")]);
    docker(&["image", "rm", &remote]);
    let again = format!("{project}:again");
    std::fs::write(
        root.join("compose.yaml"),
        format!(
            "name: {project}\nservices:\n  web:\n    image: {again}\n    build:\n      context: .\n      args: {{ BASE: \"{remote}\" }}\n      dockerfile_inline: |\n        ARG BASE=none\n        FROM $${{BASE}}\n        COPY word /again\n    labels: [\"{}\"]\n    network_mode: none\n",
            made.label()
        ),
    )
    .unwrap();
    let node = find(&mut ide, "projects", &project);
    let started = |ide: &mut Ide| {
        // What was removed from outside has to be noticed first.
        wait(ide, "nothing of it to run", |ide| {
            rows(ide, c, "projects", &project) == [format!("{project} Not started")]
        });
        ide.service_invoke(c, "compose-up", std::slice::from_ref(&node))
            .unwrap();
        wait(ide, "the question", |ide| {
            ide.service_confirmation().is_some()
        });
        let q = ide.service_confirmation().cloned().unwrap();
        let from = format!("Uses {remote}: downloaded from {host}");
        assert!(q.changes.iter().any(|l| l.contains(&from)), "{q:?}");
        agreed(ide, q.id)
    };
    // Not without who one is.
    ide.service_sign_out(c, &host).unwrap();
    let end = started(&mut ide);
    assert!(
        matches!(&end, OperationState::Failed(why) if why.contains("401 Unauthorized")),
        "{end:?}"
    );
    ide.service_sign_in(c, &host, REGISTRY_USER, REGISTRY_PASSWORD)
        .unwrap();
    assert_eq!(done(started(&mut ide)), "1 container runs");
    id_of(&again);

    // A run configuration downloads its image first. The build above did
    // not leave it under its name.
    let names = docker(&["image", "ls", "--format", "{{.Repository}}:{{.Tag}}"]);
    assert!(!names.lines().any(|n| n == remote), "{names}");
    let settings = format!("image = \"{remote}\", network = \"none\"");
    configured(&mut ide, &root, &starts("it", "container", "", &settings));
    let it = previewed(&mut ide, "it");
    assert!(it.does.contains(&from), "{:?}", it.does);
    let session = started_run(&mut ide, "it");
    all_ready(&mut ide, &session);
    ide.stop_run_session(&session).unwrap();
    all_gone(&mut ide, c, &session);
    assert_eq!(id_of(&remote), built_id, "it stays for the next one");

    // Nowhere in what Sorite keeps or wrote.
    let mut folders = vec![base.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                folders.push(path);
            } else if let Ok(bytes) = std::fs::read(&path) {
                let text = String::from_utf8_lossy(&bytes);
                assert!(!text.contains(REGISTRY_PASSWORD), "{}", path.display());
            }
        }
    }
    let said = format!("{:?}", ide.service_operations(c));
    assert!(!said.contains(REGISTRY_PASSWORD));
}

/// DS-013: volumes and networks are made, used, joined, left and removed,
/// and each step is checked from outside. What the engine's owner has
/// besides is listed in a question that is declined, and never removed.
#[test]
#[ignore = "needs a Docker engine"]
fn volumes_and_networks_are_made_joined_and_removed_by_their_names() {
    let Some(_engine) = engine() else { return };
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let made = Made::new("stores");
    let image = made.shell_image(&base);
    let label = made.label();
    let named = |what: &str| format!("{}-{what}", made.0);
    let volumes = NodeId::parse("volumes").unwrap();
    let networks = NodeId::parse("networks").unwrap();

    let mut ide = session(&base);
    let first = made.runs(&image, "waits", &[], "sleep 600");
    let c = open(&mut ide, &first);
    let done = |end: OperationState| match end {
        OperationState::Completed(said) => said,
        other => panic!("{other:?}"),
    };
    let failed = |ide: &mut Ide, action: &str, on: &NodeId| match act(ide, c, action, on) {
        OperationState::Failed(why) => why,
        other => panic!("{action}: {other:?}"),
    };
    let find = |ide: &mut Ide, group: &NodeId, label: &str| {
        let mut found = None;
        wait(ide, label, |ide| {
            ide.service_expand(c, None);
            ide.service_expand(c, Some(group));
            let list = ide.service_children(c, Some(group));
            found = list.and_then(|l| Some(l.nodes.iter().find(|n| n.label == label)?.id.clone()));
            found.is_some()
        });
        found.unwrap()
    };

    // Made in Sorite, used outside.
    let data = named("data");
    let input = [("name", &*data), ("labels", &*label)];
    let q = asked(&mut ide, c, "volume-create", &volumes, &input);
    done(agreed(&mut ide, q.id));
    let volume = find(&mut ide, &volumes, &data);
    let mount = format!("--mount=type=volume,source={data},target=/data");
    let (front, back) = (named("front"), named("back"));
    for (name, internal) in [(&front, "false"), (&back, "true")] {
        let input = [
            ("name", &**name),
            ("internal", internal),
            ("labels", &label),
        ];
        let q = asked(&mut ide, c, "network-create", &networks, &input);
        done(agreed(&mut ide, q.id));
    }
    let told = |name: &str| {
        docker(&[
            "network",
            "inspect",
            name,
            "--format",
            "{{.Driver}} {{.Internal}}",
        ])
    };
    assert_eq!(
        (told(&front), told(&back)),
        ("bridge false".into(), "bridge true".into())
    );
    let user = made.runs(
        &image,
        "user",
        &[&mount, &format!("--network={front}"), "--stop-timeout=1"],
        "echo plum > /data/word; sleep 600",
    );
    let other = made.runs(
        &image,
        "other",
        &[&format!("--network={back}")],
        "sleep 600",
    );
    let user_name = named("user");

    // Who uses what.
    let (front_node, back_node) = (
        find(&mut ide, &networks, &front),
        find(&mut ide, &networks, &back),
    );
    ide.service_open_detail(c, &volume);
    wait(&mut ide, "the volume", |ide| {
        values(ide, c, &volume).contains(&user_name)
    });
    let all = values(&ide, c, &volume);
    assert!(
        all.contains("/data") && all.contains("Read and change"),
        "{all}"
    );
    ide.service_open_detail(c, &front_node);
    wait(&mut ide, "the network", |ide| {
        values(ide, c, &front_node).contains(&user_name)
    });
    assert!(values(&ide, c, &front_node).contains("Leads out=Yes"));

    // It joins the other network while it runs, under another name.
    let input = [("container", &*user_name), ("alias", "helper")];
    let q = asked(&mut ide, c, "network-connect", &back_node, &input);
    assert!(q.changes[0].contains(&named("other")), "{q:?}");
    done(agreed(&mut ide, q.id));
    let joined = |id: &NodeId| {
        let id = id.as_str().trim_start_matches("c:");
        docker(&[
            "container",
            "inspect",
            id,
            "--format",
            "{{json .NetworkSettings.Networks}}",
        ])
    };
    assert!(joined(&user).contains(&back) && joined(&user).contains("helper"));
    let q = asked(
        &mut ide,
        c,
        "network-disconnect",
        &back_node,
        &[("container", &user_name)],
    );
    done(agreed(&mut ide, q.id));
    assert!(!joined(&user).contains(&back));

    // Used by one that runs, and by one that does not.
    for _ in 0..2 {
        let why = failed(&mut ide, "volume-remove", &volume);
        assert!(why.contains(&user_name), "{why}");
        let why = failed(&mut ide, "network-remove", &front_node);
        assert!(why.contains(&user_name), "{why}");
        docker(&["container", "stop", &user_name]);
        wait(&mut ide, "its end", |ide| {
            shown(ide, c, &user).is_some_and(|s| s.starts_with("Exited"))
        });
    }
    docker(&["container", "rm", &user_name]);
    docker(&["container", "rm", "--force", &named("other")]);
    wait(&mut ide, "both to go", |ide| {
        shown(ide, c, &user).is_none() && shown(ide, c, &other).is_none()
    });

    // A volume that leads to a folder of this computer leaves it alone.
    let folder = base.join("mine");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("word"), "plum").unwrap();
    let leads = named("leads");
    let device = format!("--opt=device={}", folder.display());
    docker(&[
        "volume",
        "create",
        "--label",
        &label,
        "--opt=type=none",
        "--opt=o=bind",
        &device,
        &leads,
    ]);
    let leads_node = find(&mut ide, &volumes, &leads);
    let bind = format!("--mount=type=volume,source={leads},target=/data");
    docker(&[
        "run",
        "--rm",
        "--network=none",
        &bind,
        &image,
        "/bin/sh",
        "-c",
        "echo pear > /data/more",
    ]);

    // What nobody uses is told by name. The rest of the engine is not ours,
    // so nobody agrees here.
    let nameless = docker(&["volume", "create", "--label", &label]);
    find(&mut ide, &volumes, &nameless);
    let since = ide.service_operations(c).len();
    let q = asked(&mut ide, c, "volumes-unused", &volumes, &[]);
    assert!(q.changes.iter().any(|l| l.contains(&nameless)), "{q:?}");
    assert!(!q.changes.iter().any(|l| l.contains(&data)), "{q:?}");
    ide.service_decline();
    let q = asked(
        &mut ide,
        c,
        "volumes-unused",
        &volumes,
        &[("named", "true")],
    );
    assert!(q.changes.iter().any(|l| l.contains(&data)), "{q:?}");
    ide.service_decline();
    let q = asked(&mut ide, c, "networks-unused", &networks, &[]);
    for name in [&front, &back] {
        assert!(q.changes.iter().any(|l| l.contains(name.as_str())), "{q:?}");
    }
    assert!(
        !q.changes.iter().any(|l| l.contains("Network bridge")),
        "{q:?}"
    );
    ide.service_decline();
    let tar = base.join("shell.tar");
    let lost = docker(&["image", "import", tar.to_str().unwrap()]);
    let images = NodeId::parse("images").unwrap();
    let q = asked(&mut ide, c, "images-unused", &images, &[]);
    docker(&["image", "rm", &lost]);
    let short = &lost["sha256:".len()..][..12];
    assert!(q.changes.iter().any(|l| l.starts_with(short)), "{q:?}");
    ide.service_decline();
    assert_eq!(ide.service_operations(c).len(), since, "nothing was done");
    assert!(!docker(&["volume", "ls", "-q", "--filter", &format!("name={data}")]).is_empty());

    for (action, on) in [
        ("volume-remove", &volume),
        ("volume-remove", &leads_node),
        ("network-remove", &front_node),
        ("network-remove", &back_node),
    ] {
        done(act(&mut ide, c, action, on));
    }
    let left = format!("label={label}");
    assert_eq!(docker(&["volume", "ls", "-q", "--filter", &left]), nameless);
    assert_eq!(docker(&["network", "ls", "-q", "--filter", &left]), "");
    assert_eq!(
        std::fs::read_to_string(folder.join("word")).unwrap(),
        "plum"
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("more")).unwrap(),
        "pear\n"
    );
}

// ---- DS-015: run configurations --------------------------------------------

use ide_core::languages::provider::OutputStream;
use ide_core::run_sessions::{ComponentState, RunMode, RunSessionId};

/// A trusted folder with these run configurations.
fn configured(ide: &mut Ide, root: &Path, text: &str) {
    std::fs::create_dir_all(root.join(".sorite")).unwrap();
    std::fs::write(
        root.join(".sorite/run.toml"),
        format!("version = 1\n{text}"),
    )
    .unwrap();
    ide.open_workspace(root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    for e in ide.run_configurations() {
        assert!(e.runnable(), "{}: {:?}", e.config.id, e.issues);
    }
}

/// A configuration that starts something in Docker.
fn starts(id: &str, run: &str, more: &str, settings: &str) -> String {
    format!(
        "\n[[configuration]]\nid = \"{id}\"\nname = \"{id}\"\ntype = \"service\"\n{more}\n\
         [configuration.service]\nservice = \"{KIND}\"\nrun = \"{run}\"\nsettings = {{ {settings} }}\n"
    )
}

/// Read what a configuration would do, and agree to it when it asks.
fn previewed(ide: &mut Ide, id: &str) -> ide_core::run_sessions::PreviewComponent {
    let since = Instant::now();
    let mut seen = None;
    wait(ide, "the preview", |ide| {
        ide.prepare_run_preview(id);
        let p = ide.run_configuration_preview(id, RunMode::Run).unwrap();
        let c = p.components[0].clone();
        let asking = |n: &String| n.contains("is asked for the command");
        assert!(c.notes.iter().all(asking), "{c:?}");
        let there = !c.args.is_empty();
        seen = Some(c);
        there
    });
    let c = seen.unwrap();
    println!(
        "{id}: known after {:?}: {:?} {:#?} {:?}",
        since.elapsed(),
        c.args,
        c.does,
        c.agree
    );
    if let Some(terms) = &c.agree {
        ide.agree_to_service_run(id, terms).unwrap();
    }
    c
}

fn components(ide: &Ide, session: &RunSessionId) -> Vec<ComponentState> {
    let session = ide.run_session(session).unwrap();
    session.components.iter().map(|c| c.state.clone()).collect()
}

fn started_run(ide: &mut Ide, id: &str) -> RunSessionId {
    ide.start_run_configuration(id, RunMode::Run).unwrap()
}

/// Wait until every part of it is ready.
fn all_ready(ide: &mut Ide, session: &RunSessionId) {
    let since = Instant::now();
    wait(ide, "everything to be ready", |ide| {
        let all = components(ide, session);
        assert!(
            !all.iter().any(|s| matches!(s, ComponentState::Failed(_))),
            "{all:?}"
        );
        all.iter().all(|s| *s == ComponentState::Ready)
    });
    println!("ready after {:?}", since.elapsed());
}

/// Wait until it ended and what it created was removed.
fn all_gone(ide: &mut Ide, c: ServiceConnectionId, session: &RunSessionId) {
    let since = Instant::now();
    wait(ide, "the end", |ide| {
        ide.run_session(session).unwrap().is_finished()
            && ide.service_operations(c).iter().all(|o| !o.state.is_live())
    });
    // The clean-up may still have to be asked for.
    wait(ide, "nothing with a mark", |ide| {
        ide.service_operations(c).iter().all(|o| !o.state.is_live()) && marks().is_empty()
    });
    println!("gone after {:?}", since.elapsed());
}

/// Everything on the engine that a run created.
fn marks() -> Vec<String> {
    let mut all = String::new();
    for what in ["container", "network"] {
        let list: &[&str] = if what == "container" {
            &["ls", "-a"]
        } else {
            &["ls"]
        };
        all += &docker(&[&[what], list, &["-q", "--filter", "label=dev.sorite.run"]].concat());
        all.push('\n');
    }
    all += &docker(&["image", "ls", "-q", "--filter", "reference=sorite-run"]);
    all.split_whitespace().map(str::to_owned).collect()
}

fn output_of(ide: &Ide, part: &str) -> String {
    let runs = ide.task_runs();
    let run = runs.iter().rev().find(|r| r.label.contains(part)).unwrap();
    let read = |s| ide.task_output(run.id, s).unwrap_or_default();
    format!(
        "{}{}",
        read(OutputStream::Stdout),
        read(OutputStream::Stderr)
    )
}

/// The acceptance case: a compound of a Compose database and a program of
/// this computer starts in order, and stopping it removes what it created.
/// A service that ran before runs on, in the same network.
#[test]
#[ignore = "needs a Docker engine"]
fn a_compound_of_a_compose_database_and_a_program_stops_only_what_it_owns() {
    let Some(_engine) = engine_alone() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let made = Made::new("compound");
    let image = made.shell_image(&base);
    let project = made.0.clone();
    let root = base.join("shop");
    std::fs::create_dir(&root).unwrap();
    let label = format!("labels: {{ sorite.test: {project} }}");
    let write = |also: &str| {
        let text = format!(
            r#"name: {project}
services:
  db:
    image: {image}
    command: ["/bin/sh", "-c", "trap 'echo db ends well; exit 0' TERM; echo db begins $$WORD; sleep 1; : > /ready; while :; do sleep 0.1; done{also}"]
    environment: {{ WORD: "${{WORD}}" }}
    {label}
    volumes: ["data:/data"]
    depends_on:
      setup: {{ condition: service_completed_successfully }}
    healthcheck: {{ test: ["CMD", "/bin/sh", "-c", "[ -e /ready ]"], interval: 1s }}
  setup:
    image: {image}
    command: ["/bin/sh", "-c", "echo set up"]
    {label}
  cache:
    image: {image}
    command: ["/bin/sh", "-c", "while :; do sleep 1; done"]
    stop_grace_period: 1s
    {label}
volumes:
  data: {{ {label} }}
networks:
  default: {{ {label} }}
"#
        );
        std::fs::write(root.join("compose.yaml"), text).unwrap();
    };
    write("");
    std::fs::write(root.join(".env"), "WORD=plum\n").unwrap();
    let app = root.join("app.sh");
    std::fs::write(&app, "#!/bin/sh\necho app begins\nexec sleep 600\n").unwrap();
    std::fs::set_permissions(&app, PermissionsExt::from_mode(0o755)).unwrap();

    let mut ide = session(&base);
    let waits = made.runs(&image, "waits", &[], "sleep 600");
    let c = open(&mut ide, &waits);
    let text = starts(
        "db",
        "compose",
        "",
        "file = \"compose.yaml\", services = \"db\"",
    ) + "\n[[configuration]]\nid = \"app\"\nname = \"app\"\ntype = \"custom\"\nprogram = \"./app.sh\"\n"
        + "\n[[configuration]]\nid = \"all\"\nname = \"all\"\ntype = \"compound\"\ncomponents = [\n"
        + "  { configuration = \"db\", ready = \"healthy\" },\n  { configuration = \"app\", after = [\"db\"] },\n]\n";
    configured(&mut ide, &root, &text);
    let plan = previewed(&mut ide, "db");
    assert!(marks().is_empty(), "a preview does nothing");
    let words = plan.agree.unwrap().words;
    assert!(words.starts_with(&format!(
        "This starts db, setup of the Compose project {project}"
    )));
    assert!(!format!("{:?}", plan.does).contains("plum"));

    // In order, and only what was asked for.
    let session = started_run(&mut ide, "all");
    let mut order = Vec::new();
    wait(&mut ide, "both", |ide| {
        let all = components(ide, &session);
        if order.last() != Some(&all) {
            order.push(all.clone());
        }
        all == [ComponentState::Ready, ComponentState::Ready]
    });
    println!("{order:?}");
    assert!(
        order
            .iter()
            .all(|s| s[0] == ComponentState::Ready || s[1] == ComponentState::Waiting),
        "{order:?}"
    );
    let names = || {
        let filter = format!("label=com.docker.compose.project={project}");
        let all = docker(&[
            "container",
            "ls",
            "-a",
            "--filter",
            &filter,
            "--format",
            "{{.Names}} {{.State}}",
        ]);
        let mut all: Vec<String> = all
            .lines()
            .map(|l| l.replace(&format!("{project}-"), ""))
            .collect();
        all.sort();
        all
    };
    assert_eq!(names(), ["db-1 running", "setup-1 exited"]);
    wait(&mut ide, "their output", |ide| {
        output_of(ide, "db").contains("db begins plum")
            && output_of(ide, "app").contains("app begins")
    });
    ide.stop_run_session(&session).unwrap();
    all_gone(&mut ide, c, &session);
    assert_eq!(names(), [""; 0]);
    let of_project = format!("label=com.docker.compose.project={project}");
    assert_eq!(
        docker(&["network", "ls", "-q", "--filter", &of_project]),
        ""
    );
    // Its data stays.
    assert_ne!(docker(&["volume", "ls", "-q", "--filter", &of_project]), "");

    // Now one of them runs before, started outside, in the same network.
    let file = root.join("compose.yaml");
    docker(&[
        "compose",
        "--file",
        file.to_str().unwrap(),
        "up",
        "--detach",
        "cache",
    ]);
    let cache = format!("{project}-cache-1");
    let network = || docker(&["network", "ls", "-q", "--no-trunc", "--filter", &of_project]);
    let is = |what: &str| docker(&["container", "inspect", &cache, "--format", what]);
    let before = (network(), is("{{.Id}} {{.State.StartedAt}}"));
    for services in ["db, cache", ""] {
        let settings = format!("file = \"compose.yaml\", services = \"{services}\"");
        configured(&mut ide, &root, &starts("db", "compose", "", &settings));
        let plan = previewed(&mut ide, "db");
        assert!(plan.agree.is_some(), "another thing than before");
        let stays = format!("Container {cache}: stays as it is");
        assert!(plan.does.contains(&stays), "{:?}", plan.does);
        let session = started_run(&mut ide, "db");
        all_ready(&mut ide, &session);
        ide.stop_run_session(&session).unwrap();
        all_gone(&mut ide, c, &session);
        assert_eq!(names(), ["cache-1 running"]);
        assert_eq!((network(), is("{{.Id}} {{.State.StartedAt}}")), before);
    }

    // Something other than what was agreed to is not started.
    write("; echo more");
    let session = started_run(&mut ide, "db");
    wait(&mut ide, "the refusal", |ide| {
        ide.run_session(&session).unwrap().is_finished()
    });
    let end = components(&ide, &session);
    assert!(
        matches!(&end[0], ComponentState::Failed(why) if why.contains("Agree to that")),
        "{end:?}"
    );
    assert_eq!(names(), ["cache-1 running"]);
}

/// Two runs of one project at once: neither takes from the other.
#[test]
#[ignore = "needs a Docker engine"]
fn two_runs_of_one_project_leave_each_other_alone() {
    let Some(_engine) = engine_alone() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let made = Made::new("two");
    let image = made.shell_image(&base);
    let project = made.0.clone();
    let root = base.join("shop");
    std::fs::create_dir(&root).unwrap();
    let service = |name: &str| {
        format!(
            "  {name}:\n    image: {image}\n    command: [\"/bin/sh\", \"-c\", \"trap 'exit 0' TERM; while :; do sleep 0.1; done\"]\n    labels: {{ sorite.test: {project} }}\n"
        )
    };
    let text = format!(
        "name: {project}\nservices:\n{}{}networks:\n  default: {{ labels: {{ sorite.test: {project} }} }}\n",
        service("one"),
        service("two")
    );
    std::fs::write(root.join("compose.yaml"), text).unwrap();
    let mut ide = session(&base);
    let waits = made.runs(&image, "waits", &[], "sleep 600");
    let c = open(&mut ide, &waits);
    let of = |s: &str| {
        starts(
            s,
            "compose",
            "",
            &format!("file = \"compose.yaml\", services = \"{s}\""),
        )
    };
    configured(&mut ide, &root, &(of("one") + &of("two")));
    let network = || {
        let filter = format!("label=com.docker.compose.project={project}");
        docker(&["network", "ls", "-q", "--no-trunc", "--filter", &filter])
    };
    previewed(&mut ide, "one");
    let one = started_run(&mut ide, "one");
    all_ready(&mut ide, &one);
    let made_first = network();
    previewed(&mut ide, "two");
    let two = started_run(&mut ide, "two");
    all_ready(&mut ide, &two);
    assert_eq!(network(), made_first, "nobody lost their network");
    // The network belongs to the first and is still in use: that is said,
    // and the second goes on.
    ide.stop_run_session(&one).unwrap();
    wait(&mut ide, "the first to be gone", |ide| {
        ide.run_session(&one).unwrap().is_finished()
            && ide
                .service_operations(c)
                .iter()
                .any(|o| o.title == "Clean up after one" && !o.state.is_live())
    });
    println!("{:?}", ide.service_operations(c).last().unwrap().state);
    assert_eq!(network(), made_first);
    assert_eq!(components(&ide, &two), [ComponentState::Ready]);
    ide.stop_run_session(&two).unwrap();
    wait(&mut ide, "the second to be gone", |ide| {
        ide.service_operations(c)
            .iter()
            .any(|o| o.title == "Clean up after two" && !o.state.is_live())
    });
}

/// A container runs a command on the folder of the workspace: its problems
/// are found here, a secret is in nothing Sorite writes, and what it is
/// given is what the preview said.
#[test]
#[ignore = "needs a Docker engine"]
fn a_command_runs_in_a_container_as_its_preview_said() {
    let Some(_engine) = engine_alone() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let made = Made::new("container");
    let image = made.shell_image(&base);
    let root = base.join("shop");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir(root.join("out")).unwrap();
    std::fs::write(root.join("src/a.c"), "x\n").unwrap();
    let volume = format!("{}-data", made.0);
    docker(&["volume", "create", "--label", &made.label(), &volume]);
    let script = "/bin/sh\\n-c\\necho /work/src/a.c:1:1: error: $WORD > /dev/stderr; echo $PWD; echo > src/b.c; echo > out/made; exit 3";
    let settings = format!(
        "image = \"{image}\", command = \"{script}\", folder = \"read\", network = \"none\", mounts = \"{volume}:/data\\n./out:/work/out\""
    );
    let more = "problems = \"colons\"\nenv = [{ name = \"WORD\", secret = \"word\" }]\n";
    let waits_text = format!(
        "image = \"{image}\", command = \"/bin/sh\\n-c\\ntrap 'echo ends well; exit 0' TERM; echo begins; while :; do sleep 0.1; done\", network = \"none\""
    );
    let mut ide = session(&base);
    let waits = made.runs(&image, "waits", &[], "sleep 600");
    let c = open(&mut ide, &waits);
    let text = starts("check", "container", more, &settings)
        + &starts("waits", "container", "", &waits_text);
    configured(&mut ide, &root, &text);
    ide.open_credentials();
    wait(&mut ide, "credentials", |ide| {
        ide.credential_status().loaded
    });
    ide.set_run_secret("word", Some("kiwi-31".into())).unwrap();

    let plan = previewed(&mut ide, "check");
    let words = plan.agree.clone().unwrap().words;
    assert!(
        words.contains(&format!("can change {}", root.join("out").display())),
        "{words}"
    );
    let session = started_run(&mut ide, "check");
    all_gone(&mut ide, c, &session);
    let end = components(&ide, &session);
    assert!(
        matches!(&end[0], ComponentState::Failed(why) if why.contains('3')),
        "{end:?}"
    );
    let run = ide.task_runs().pop().unwrap().id;
    let record = ide.task_launch(run).unwrap();
    let mark = record
        .args
        .iter()
        .find_map(|a| a.strip_prefix("--label=dev.sorite.run="));
    let mark = mark.unwrap().to_owned();
    let as_shown: Vec<_> = record
        .args
        .iter()
        .map(|a| a.replace(&mark, "sorite-run"))
        .collect();
    assert_eq!(as_shown, plan.args);
    assert!(!format!("{:?} {plan:?}", record.args).contains("kiwi"));
    assert!(output_of(&ide, "check").lines().any(|l| l == "/work"));
    let problems = ide.task_result_snapshot(run).unwrap().problems;
    assert_eq!(
        problems[0].location,
        Some(root.join("src/a.c")),
        "{problems:?}"
    );
    assert_eq!(problems[0].diagnostic.message, "******");
    assert!(!root.join("src/b.c").exists(), "it could only read");
    assert!(
        root.join("out/made").exists(),
        "and change what it was given"
    );
    docker(&["volume", "inspect", &volume]);

    // Stopping it lets the program end by itself.
    previewed(&mut ide, "waits");
    let session = started_run(&mut ide, "waits");
    all_ready(&mut ide, &session);
    wait(&mut ide, "its output", |ide| {
        output_of(ide, "waits").contains("begins")
    });
    ide.stop_run_session(&session).unwrap();
    all_gone(&mut ide, c, &session);
    assert!(output_of(&ide, "waits").contains("ends well"));
}

/// The folder of the Sorite that [`what_a_killed_sorite_left_is_offered_at_the_next_start`]
/// kills.
const KILLED: &str = "SORITE_TEST_KILLED_IN";

/// Not a test by itself: the process that is killed in the middle of a run.
#[test]
#[ignore = "started by another test"]
fn a_sorite_that_runs_something_until_it_is_killed() {
    let Some(base) = std::env::var_os(KILLED).map(PathBuf::from) else {
        return;
    };
    let mut ide = session(&base);
    ide.open_workspace(&base.join("shop")).unwrap();
    previewed(&mut ide, "waits");
    started_run(&mut ide, "waits");
    loop {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Sorite is killed while a container runs for it (P4H-014). The next one
/// finds the container by its mark without its project being open, says so,
/// and removes it only when asked.
#[test]
#[ignore = "needs a Docker engine"]
fn what_a_killed_sorite_left_is_offered_at_the_next_start() {
    let Some(_engine) = engine_alone() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let made = Made::new("killed");
    let image = made.shell_image(&base);
    let root = base.join("shop");
    std::fs::create_dir_all(&root).unwrap();
    let text = starts(
        "waits",
        "container",
        "",
        &format!(
            "image = \"{image}\", command = \"/bin/sh\\n-c\\nwhile :; do sleep 0.1; done\", network = \"none\""
        ),
    );
    let mut ide = session(&base);
    let other = made.runs(&image, "other", &[], "sleep 600");
    open(&mut ide, &other);
    configured(&mut ide, &root, &text);
    drop(ide);

    let mut killed = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "a_sorite_that_runs_something_until_it_is_killed",
        ])
        .env(KILLED, &base)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let running = || {
        let filter = "label=dev.sorite.run";
        docker(&["container", "ls", "-q", "--filter", filter])
    };
    let since = Instant::now();
    while running().trim().is_empty() {
        assert!(since.elapsed() < Duration::from_secs(60), "it never ran");
        assert!(killed.try_wait().unwrap().is_none(), "it ended by itself");
        std::thread::sleep(Duration::from_millis(100));
    }
    killed.kill().unwrap();
    killed.wait().unwrap();

    let mut ide = session(&base);
    ide.services_shown(false);
    wait(&mut ide, "the offer", |ide| !ide.services_left().is_empty());
    let left = ide.services_left();
    println!("left: {left:?}");
    assert_eq!((left.len(), left[0].0.as_str()), (1, "waits"));
    assert_eq!(left[0].1.len(), 1);
    assert!(!running().trim().is_empty(), "nothing goes by itself");

    ide.services_remove_left();
    let folder = ide.config_paths().service_runs();
    wait(&mut ide, "the record to go", |_| {
        std::fs::read_dir(&folder).unwrap().count() == 0
    });
    assert_eq!(marks(), Vec::<String>::new());
    assert!(
        docker(&[
            "container",
            "ls",
            "-q",
            "--filter",
            &format!("label={}", made.label())
        ])
        .split_whitespace()
        .count()
            == 1,
        "the container that is not Sorite's runs on"
    );
}

/// An image is built for a run and goes with it; one that does not build
/// starts nothing, and a run that is stopped meanwhile leaves nothing.
#[test]
#[ignore = "needs a Docker engine"]
fn a_dockerfile_is_built_and_run_and_nothing_of_it_stays() {
    let Some(_engine) = engine_alone() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let made = Made::new("dockerfile");
    let image = made.shell_image(&base);
    let root = base.join("shop");
    std::fs::create_dir(&root).unwrap();
    let write = |step: &str| {
        let text = format!(
            "FROM {image}\nARG WORD\nRUN --network=none {step}\nCMD [\"/bin/sh\", \"-c\", \"read a < /word; echo it says $a\"]\n"
        );
        std::fs::write(root.join("Dockerfile"), text).unwrap();
    };
    write("echo $WORD > /word");
    let mut ide = session(&base);
    let waits = made.runs(&image, "waits", &[], "sleep 600");
    let c = open(&mut ide, &waits);
    let settings = "file = \"Dockerfile\", args = \"WORD=plum\", network = \"none\"";
    configured(&mut ide, &root, &starts("shop", "dockerfile", "", settings));
    previewed(&mut ide, "shop");
    let session = started_run(&mut ide, "shop");
    all_gone(&mut ide, c, &session);
    assert!(output_of(&ide, "shop").contains("it says plum"));
    assert!(!matches!(
        components(&ide, &session)[0],
        ComponentState::Failed(_)
    ));

    // Its text changes all day: that is not asked about again.
    write("echo $WORD again > /word");
    let session = started_run(&mut ide, "shop");
    all_gone(&mut ide, c, &session);
    assert!(output_of(&ide, "shop").contains("it says plum again"));

    let runs = ide.task_runs().len();
    write("exit 4");
    let session = started_run(&mut ide, "shop");
    all_gone(&mut ide, c, &session);
    let end = components(&ide, &session);
    assert!(
        matches!(&end[0], ComponentState::Failed(why) if why.contains("the build failed")),
        "{end:?}"
    );
    write("sleep 299");
    let session = started_run(&mut ide, "shop");
    let sleeps = || {
        let all = Command::new("pgrep").args(["-fx", "sleep 299"]).output();
        all.unwrap().status.success()
    };
    wait(&mut ide, "its build", |_| sleeps());
    ide.stop_run_session(&session).unwrap();
    all_gone(&mut ide, c, &session);
    wait(&mut ide, "the builder to stop too", |_| !sleeps());
    assert_eq!(ide.task_runs().len(), runs, "nothing was started");
}
