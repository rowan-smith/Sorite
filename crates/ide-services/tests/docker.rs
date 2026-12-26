//! The Docker service in a session (DS-007), with a stand-in for the Docker
//! CLI that behaves as the files beside it say. `docker_real.rs` does the
//! same against a real engine.
#![cfg(feature = "docker")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::contracts::{NodeId, ServiceClass, ServiceConnectionId};
use ide_core::credentials::{CredentialChoice, MemoryStore};
use ide_core::services::{AccessAsk, ConnectionState, ConnectionView};
use ide_core::{Ide, IdeOptions};
use ide_svc_docker::{Docker, KIND};

const VERSION: &str =
    include_str!("../../../extensions/services/docker/tests/fixtures/version-29.9.3.json");

fn fake_docker() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-docker{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-svc-docker", "--bin", "ide-fake-docker"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

/// Something that looks like an engine's address on this system.
struct Engine {
    address: String,
    #[cfg(unix)]
    _socket: std::os::unix::net::UnixListener,
}

impl Engine {
    fn new(base: &Path, name: &str) -> Self {
        #[cfg(unix)]
        {
            let path = base.join(name);
            Self {
                address: format!("unix://{}", path.display()),
                _socket: std::os::unix::net::UnixListener::bind(path).unwrap(),
            }
        }
        #[cfg(not(unix))]
        {
            let _ = base;
            Self {
                address: format!("npipe:////./pipe/sorite-test-{name}"),
            }
        }
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    base: PathBuf,
    /// Where the stand-in is, with the files that tell it what to do.
    bin: PathBuf,
    ide: Ide,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let bin = base.join("bin");
    std::fs::create_dir(&bin).unwrap();
    let program = bin.join(format!("docker{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(fake_docker(), &program).unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.credentials = CredentialChoice::Store(Arc::new(MemoryStore::default()));
    let mut ide = Ide::new(options);
    ide.register_service_provider(KIND, Arc::new(Docker::for_home(Some(base.clone()))));
    ide.service_program_for_test(KIND, program);
    ide.services_shown(true);
    let f = Fixture {
        _dir: dir,
        base,
        bin,
        ide,
    };
    f.says("version.out", VERSION);
    f
}

fn view(ide: &Ide, c: ServiceConnectionId) -> ConnectionView {
    ide.service_connections()
        .into_iter()
        .find(|v| v.id == c)
        .unwrap()
}

impl Fixture {
    fn says(&self, file: &str, text: &str) {
        std::fs::write(self.bin.join(file), text).unwrap();
    }

    fn wait(&mut self, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(&mut self.ide) {
            assert!(
                Instant::now() < deadline,
                "never: {what}; {:?}",
                self.ide.service_connections()
            );
            self.ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn add(&mut self, kind: &str, settings: &[(&str, &str)]) -> ServiceConnectionId {
        let settings: BTreeMap<String, String> = settings
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        self.ide
            .add_service_connection(KIND, kind, "Docker", settings)
            .unwrap()
    }

    /// Ask for access and return where it leads, or why nobody knows.
    fn asked(&mut self, c: ServiceConnectionId) -> Result<(u64, String), String> {
        self.ide.service_ask_access(c);
        self.wait("the request", |ide| {
            matches!(
                ide.service_access_request(),
                Some(AccessAsk::Ready(_) | AccessAsk::Failed { .. })
            )
        });
        match self.ide.service_access_request() {
            Some(AccessAsk::Ready(r)) => Ok((r.id, r.endpoint.clone().unwrap_or_default())),
            Some(AccessAsk::Failed { reason, .. }) => Err(reason.clone()),
            other => panic!("{other:?}"),
        }
    }

    fn allow(&mut self, c: ServiceConnectionId) -> String {
        let (request, endpoint) = self.asked(c).unwrap();
        self.ide
            .service_allow(request, &[ServiceClass::Inspect].into())
            .unwrap();
        endpoint
    }

    fn connected(&mut self, c: ServiceConnectionId) {
        self.wait("connected", |ide| {
            matches!(view(ide, c).state, ConnectionState::Connected(_))
        });
    }

    fn trouble(&mut self, c: ServiceConnectionId) -> String {
        self.wait("a reason", |ide| {
            matches!(view(ide, c).state, ConnectionState::Unavailable(_))
        });
        match view(&self.ide, c).state {
            ConnectionState::Unavailable(reason) => reason,
            other => panic!("{other:?}"),
        }
    }

    /// How the stand-in was started: arguments, then `env NAME`.
    fn calls(&self) -> Vec<Vec<String>> {
        std::fs::read_to_string(self.bin.join("calls"))
            .unwrap_or_default()
            .split("\n\n")
            .filter(|c| !c.trim().is_empty())
            .map(|c| c.trim().lines().map(str::to_owned).collect())
            .collect()
    }
}

#[test]
fn the_manifest_and_the_probes_are_accepted() {
    use ide_core::extensions::Manifest;
    for manifest in ide_services::MANIFESTS {
        if let Err(problems) = Manifest::parse(manifest) {
            panic!("{problems}");
        }
    }
    let f = fixture();
    let headers = f.ide.provider_headers();
    let probes = headers
        .iter()
        .find(|h| h.id.to_string() == "sorite.toolchains/docker");
    assert!(probes.is_some(), "{headers:?}");
}

#[test]
fn nothing_runs_before_a_person_allows_it_and_then_only_as_declared() {
    let mut f = fixture();
    let engine = Engine::new(&f.base, "engine");
    let kinds = f.ide.service_kinds();
    assert!(
        kinds
            .iter()
            .any(|k| k.descriptor.id.as_str() == KIND && k.off.is_none())
    );
    let c = f.add("engine", &[("address", &engine.address)]);
    f.ide.service_connect(c);
    f.ide.poll(Instant::now());
    let (_, endpoint) = f.asked(c).unwrap();
    assert_eq!(endpoint, engine.address);
    assert!(f.calls().is_empty(), "looking at an address runs nothing");

    f.allow(c);
    f.connected(c);
    assert!(matches!(
        view(&f.ide, c).state,
        ConnectionState::Connected(s) if s.contains("Docker Engine - Community 29.9.3")
    ));
    f.wait("the engine", |ide| {
        ide.service_expand(c, None);
        ide.service_children(c, None)
            .is_some_and(|l| !l.nodes.is_empty())
    });
    let node = NodeId::parse("engine").unwrap();
    f.ide.service_open_detail(c, &node);
    f.wait("its detail", |ide| {
        format!("{:?}", ide.service_detail(c, &node)).contains("containerd")
    });

    let calls = f.calls();
    let mut folders = Vec::new();
    for call in &calls {
        let args: Vec<&str> = call
            .iter()
            .map(String::as_str)
            .filter(|a| !a.starts_with("env "))
            .collect();
        let [config, folder, rest @ ..] = &args[..] else {
            panic!("{call:?}")
        };
        assert_eq!(*config, "--config");
        assert_eq!(rest[..2], ["--host", &engine.address]);
        assert!(["version", "events"].contains(&rest[2]), "{rest:?}");
        folders.push(PathBuf::from(folder));
        for changes in ["DOCKER_", "BUILDX_", "BUILDKIT_", "COMPOSE_"] {
            let named = format!("env {changes}");
            assert!(!call.iter().any(|a| a.starts_with(&named)), "{call:?}");
        }
    }
    folders.dedup();
    let [settings] = &folders[..] else {
        panic!("one settings folder: {folders:?}")
    };
    assert_eq!(std::fs::read_dir(settings).unwrap().count(), 0);
    let settings = settings.clone();
    drop(f);
    assert!(!settings.exists(), "it goes with the session");
}

#[test]
fn a_context_is_followed_only_to_this_computer_and_a_change_is_noticed() {
    let mut f = fixture();
    let (one, two) = (Engine::new(&f.base, "one"), Engine::new(&f.base, "two"));
    f.says("context.out", &format!("{}\n", one.address));
    let c = f.add("context", &[("context", "work")]);
    assert_eq!(f.allow(c), one.address);
    f.connected(c);
    let calls = f.calls();
    let context = calls
        .iter()
        .find(|c| c.contains(&"inspect".into()))
        .unwrap();
    // Only here the person's own settings are read: contexts are in them.
    assert_eq!(
        context[..7],
        [
            "--context",
            "default",
            "context",
            "inspect",
            "work",
            "--format",
            "{{.Endpoints.docker.Host}}"
        ]
    );

    // The same name leads elsewhere now.
    f.says("context.out", &two.address);
    f.ide.service_disconnect(c);
    f.ide.service_connect(c);
    f.wait("the question", |ide| {
        matches!(view(ide, c).state, ConnectionState::NeedsAccess(_))
    });
    assert!(
        !f.calls().iter().any(|c| c.contains(&two.address)),
        "it was not used"
    );

    for (leads, why) in [
        ("tcp://127.0.0.1:2375", "over the network"),
        ("ssh://me@there", "over the network"),
        ("nonsense", "whole path"),
    ] {
        f.says("context.out", leads);
        let c = f.add("context", &[("context", "work")]);
        let reason = f.asked(c).unwrap_err();
        assert!(reason.contains(why), "{leads}: {reason}");
    }
    f.says("context.out", "");
    f.says("context.err", "context \"work\": context not found");
    f.says("context.code", "1");
    let c = f.add("context", &[("context", "work")]);
    assert!(f.asked(c).unwrap_err().contains("not found"));

    let before = f.calls().len();
    let c = f.add("context", &[("context", "--help")]);
    assert!(f.asked(c).unwrap_err().contains("not a name"));
    assert_eq!(f.calls().len(), before, "it was never an argument");
}

#[test]
fn an_engine_that_cannot_be_used_says_why() {
    let mut f = fixture();
    let engine = Engine::new(&f.base, "engine");
    for (out, err, why) in [
        (VERSION.replace("\"1.56\"", "\"1.43\""), "", "Docker 25"),
        (
            VERSION.replace("\"Engine\"", "\"Podman Engine\""),
            "",
            "not a Docker engine",
        ),
        (
            r#"{"Client":{"Version":"29.9.3"},"Server":null}"#.to_owned(),
            "permission denied while trying to connect",
            "administrator",
        ),
        (
            r#"{"Client":{"Version":"29.9.3"},"Server":null}"#.to_owned(),
            "failed to connect to the docker API",
            "does not answer",
        ),
        ("not json".to_owned(), "", "no answer Sorite can read"),
    ] {
        f.says("version.out", &out);
        f.says("version.err", err);
        let c = f.add("engine", &[("address", &engine.address)]);
        f.allow(c);
        let reason = f.trouble(c);
        assert!(reason.contains(why), "{why}: {reason}");
        f.ide.remove_service_connection(c);
    }
}

#[test]
fn taking_it_back_and_turning_docker_off_stop_what_runs() {
    let mut f = fixture();
    let engine = Engine::new(&f.base, "engine");
    let running = |ide: &mut Ide| ide.service_programs_for_test() > 0;
    f.says("wait", "");
    let c = f.add("engine", &[("address", &engine.address)]);
    f.allow(c);
    f.wait("a program", running);
    f.ide.service_withdraw_access(c);
    f.wait("the end of it", |ide| ide.service_programs_for_test() == 0);
    assert!(matches!(
        view(&f.ide, c).state,
        ConnectionState::NeedsAccess(_)
    ));

    let before = f.calls().len();
    f.allow(c);
    f.wait("a program", running);
    // It runs before it has written down that it was called.
    let end = Instant::now() + Duration::from_secs(20);
    while f.calls().len() == before {
        assert!(Instant::now() < end, "the program never said it was called");
        std::thread::sleep(Duration::from_millis(5));
    }
    let before = f.calls().len();
    f.ide.set_extension_enabled("sorite.docker", false).unwrap();
    f.wait("the end of it", |ide| ide.service_programs_for_test() == 0);
    let docker = f.ide.service_kinds();
    let docker = docker.iter().find(|k| k.descriptor.id.as_str() == KIND);
    assert!(docker.is_none_or(|k| k.off.is_some()));
    f.ide.service_connect(c);
    for _ in 0..50 {
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(f.calls().len(), before, "a disabled service runs nothing");

    // Back on, it is as before.
    std::fs::remove_file(f.bin.join("wait")).unwrap();
    f.ide.set_extension_enabled("sorite.docker", true).unwrap();
    f.ide.service_connect(c);
    f.connected(c);
}

fn node(id: &str) -> NodeId {
    NodeId::parse(id).unwrap()
}

/// One line of `docker container ls` as the provider asks for it.
fn container(id: &str, name: &str, state: &str, project: &str) -> String {
    format!(
        r#"{{"id":"{id}","names":"{name}","image":"shop:1","state":"{state}","status":"{state}","ports":"","created":"","networks":"","mounts":"","project":"{project}","service":"web","files":""}}"#
    ) + "\n"
}

fn event(kind: &str, action: &str, id: &str, project: &str) -> String {
    format!(
        r#"{{"type":"{kind}","action":"{action}","id":"{id}","project":"{project}","service":"web"}}"#
    ) + "\n"
}

/// The rows under `parent`, as `label status`, while it is on screen.
fn rows(ide: &mut Ide, c: ServiceConnectionId, parent: &str) -> Vec<String> {
    let parent = node(parent);
    ide.service_expand(c, Some(&parent));
    let Some(list) = ide.service_children(c, Some(&parent)) else {
        return Vec::new();
    };
    let status = |n: &ide_core::contracts::ResourceNode| {
        n.status
            .as_ref()
            .map(|s| s.label.clone())
            .unwrap_or_default()
    };
    let rows = list.nodes.iter();
    rows.map(|n| format!("{} {}", n.label, status(n)).trim().to_owned())
        .collect()
}

impl Fixture {
    /// A connection whose groups were read.
    fn open(&mut self) -> (Engine, ServiceConnectionId) {
        self.says("events.out", "");
        let engine = Engine::new(&self.base, "engine");
        let c = self.add("engine", &[("address", &engine.address)]);
        self.allow(c);
        self.connected(c);
        self.wait("the groups", |ide| {
            ide.service_expand(c, None);
            ide.service_children(c, None)
                .is_some_and(|l| l.nodes.len() == 6)
        });
        (engine, c)
    }

    fn happens(&self, event: &str) {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(self.bin.join("events.out"))
            .unwrap();
        file.write_all(event.as_bytes()).unwrap();
    }

    fn shows(&mut self, c: ServiceConnectionId, parent: &str, want: &[&str]) {
        self.wait(&format!("{want:?} under {parent}"), |ide| {
            rows(ide, c, parent) == want
        });
    }

    fn count(&self, word: &str) -> usize {
        let calls = self.calls();
        calls.iter().filter(|c| c.iter().any(|a| a == word)).count()
    }
}

/// DS-008: the tree follows what the engine says, and reads again only
/// what that touches.
#[test]
fn the_tree_follows_what_the_engine_says() {
    let mut f = fixture();
    let (api, db) = ("a1", "d1");
    let both = container(api, "api", "running", "shop") + &container(db, "db", "exited", "");
    f.says("container.out", &both);
    f.says(
        "image.out",
        "{\"id\":\"sha256:e1\",\"repository\":\"shop\",\"tag\":\"1\",\"size\":\"9MB\",\"containers\":\"1\"}\n",
    );
    let (_engine, c) = f.open();
    f.shows(c, "containers", &["api Running", "db Exited"]);
    f.shows(c, "projects", &["shop Running"]);
    f.shows(c, "p:shop", &["web Running"]);
    f.shows(c, "s:4:shopweb", &["api Running"]);
    f.shows(c, "images", &["shop:1"]);
    f.wait("the events", |ide| ide.service_programs_for_test() == 1);

    // It stops: its two rows and those that count it, and no list of images.
    let images = f.count("image");
    let stopped = container(api, "api", "exited", "shop") + &container(db, "db", "exited", "");
    f.says("container.out", &stopped);
    f.happens(&event("container", "die", api, "shop"));
    f.shows(c, "containers", &["api Exited", "db Exited"]);
    f.shows(c, "s:4:shopweb", &["api Exited"]);
    f.shows(c, "projects", &["shop Stopped"]);
    assert_eq!(f.count("image"), images);

    // Renamed, created and removed.
    let renamed =
        container(api, "front", "exited", "shop") + &container("e1", "new", "created", "");
    f.says("container.out", &renamed);
    f.happens(&event("container", "rename", api, "shop"));
    f.shows(c, "containers", &["front Exited", "new Created"]);

    // A check of a container's health runs a command. Nothing is read.
    let before = f.calls().len();
    f.happens(&event("container", "exec_start: sh -c secret", api, "shop"));
    let end = Instant::now() + Duration::from_millis(400);
    while Instant::now() < end {
        f.ide.poll(Instant::now());
        rows(&mut f.ide, c, "containers");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(f.calls().len(), before);
    assert_eq!(f.count("events"), 1, "one for the whole connection");
}

/// A thousand events cost a few reads, not a thousand.
#[test]
fn a_burst_of_events_is_read_once_for_all() {
    let mut f = fixture();
    f.says("container.out", "");
    let (_engine, c) = f.open();
    f.shows(c, "containers", &[]);
    f.wait("the events", |ide| ide.service_programs_for_test() == 1);
    let before = f.count("container");
    let all: String = (0..1000)
        .map(|i| container(&format!("{i:04x}"), &format!("n{i:04}"), "running", ""))
        .collect();
    f.says("container.out", &all);
    let burst: String = (0..1000)
        .map(|i| event("container", "create", &format!("{i:04x}"), ""))
        .collect();
    f.happens(&burst);
    f.wait("a full page", |ide| rows(ide, c, "containers").len() == 500);
    let list = f
        .ide
        .service_children(c, Some(&node("containers")))
        .unwrap();
    assert_eq!((list.total, list.more), (Some(1000), true));
    f.wait("the rest", |ide| {
        // Asked for again if a change is being read just then.
        ide.service_more(c, Some(&node("containers")));
        rows(ide, c, "containers").len() == 1000
    });
    let reads = f.count("container") - before;
    assert!(reads <= 20, "{reads} reads for 1000 events");
}

/// All pages come from one list, unless something changed since.
#[test]
fn the_pages_of_a_long_list_are_read_once() {
    let mut f = fixture();
    let all = |state: &str| -> String {
        (0..1200)
            .map(|i| container(&format!("{i:04x}"), &format!("n{i:04}"), state, ""))
            .collect()
    };
    f.says("container.out", &all("running"));
    let (_engine, c) = f.open();
    let parent = node("containers");
    f.wait("the first page", |ide| {
        rows(ide, c, "containers").len() == 500
    });
    f.wait("the events", |ide| ide.service_programs_for_test() == 1);
    for want in [1000, 1200] {
        f.wait("the next page", |ide| {
            ide.service_more(c, Some(&parent));
            rows(ide, c, "containers").len() >= want
        });
    }
    assert_eq!(f.count("container"), 1);

    // One stopped: it is read, and a new first page is a new list.
    f.says("container.out", &all("exited"));
    f.happens(&event("container", "die", "0007", ""));
    f.wait("its state", |ide| {
        rows(ide, c, "containers")[7] == "n0007 Exited"
    });
    f.ide.service_refresh(c);
    f.wait("all of them", |ide| {
        let rows = rows(ide, c, "containers");
        rows.len() == 1200 && rows.iter().all(|r| r.ends_with("Exited"))
    });
    assert_eq!(f.count("container"), 3);
}

/// A change that comes while a list is being read is not lost.
#[test]
fn a_change_during_a_read_is_seen() {
    let mut f = fixture();
    f.says("container.out", &container("a1", "api", "running", ""));
    let (_engine, c) = f.open();
    f.wait("the events", |ide| ide.service_programs_for_test() == 1);
    // The program has read its answer and is slow to give it.
    f.says("container.late", "");
    f.wait("the read", |ide| {
        rows(ide, c, "containers");
        ide.service_programs_for_test() == 2
    });
    while !f.bin.join("container.read").exists() {
        std::thread::sleep(Duration::from_millis(1));
    }
    f.says("container.out", &container("a1", "api", "exited", ""));
    f.happens(&event("container", "die", "a1", ""));
    let end = Instant::now() + Duration::from_millis(600);
    while Instant::now() < end {
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(1));
    }
    std::fs::remove_file(f.bin.join("container.late")).unwrap();
    f.shows(c, "containers", &["api Exited"]);
}

/// The engine restarts: the tree is read again once it answers.
#[test]
fn an_engine_that_comes_back_is_read_again() {
    let mut f = fixture();
    f.says("container.out", &container("a1", "api", "running", ""));
    let (_engine, c) = f.open();
    f.shows(c, "containers", &["api Running"]);
    f.wait("the events", |ide| ide.service_programs_for_test() == 1);
    f.says("version.code", "1");
    f.says(
        "version.out",
        r#"{"Client":{"Version":"29.9.3"},"Server":null}"#,
    );
    f.says("events.end", "");
    f.says("container.out", &container("a1", "api", "exited", ""));
    let asked = f.count("version");
    let end = Instant::now() + Duration::from_secs(20);
    while f.count("version") == asked {
        assert!(Instant::now() < end, "nobody looked");
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    std::fs::remove_file(f.bin.join("events.end")).unwrap();
    std::fs::remove_file(f.bin.join("version.code")).unwrap();
    f.says("version.out", VERSION);
    f.shows(c, "containers", &["api Exited"]);
    assert_eq!(view(&f.ide, c).unwatched, None);
}

/// A person narrows the tree: words for the names, `label:` for labels,
/// and the choices of the service.
#[test]
fn the_tree_is_narrowed_by_name_label_and_state() {
    use ide_core::contracts::ServiceFilter;
    let mut f = fixture();
    let all = container("a1", "api", "running", "shop") + &container("d1", "db", "exited", "");
    f.says("container.out", &all);
    let (_engine, c) = f.open();
    f.shows(c, "containers", &["api Running", "db Exited"]);
    let filter = |text: &str, state: Option<&str>| ServiceFilter {
        text: text.into(),
        facets: state
            .map(|s| ("state".to_owned(), s.to_owned()))
            .into_iter()
            .collect(),
    };
    f.ide.service_filter(c, filter("AP label:team=a", None));
    f.shows(c, "containers", &["api Running"]);
    let last = f.calls().into_iter().rev();
    let last = last.into_iter().find(|c| c.contains(&"container".into()));
    assert!(last.unwrap().contains(&"--filter=label=team=a".into()));

    f.ide.service_filter(c, filter("", Some("running")));
    f.shows(c, "containers", &["api Running"]);
    // What starts now belongs in the narrowed list.
    f.says("container.out", &all.replace("exited", "running"));
    f.happens(&event("container", "start", "d1", ""));
    f.shows(c, "containers", &["api Running", "db Running"]);
}

/// What the engine or the program says wrongly is told, not guessed at.
#[test]
fn a_list_that_cannot_be_read_says_why() {
    let mut f = fixture();
    f.says("container.out", "{\"id\":\"a1\"}\n<html>\n");
    f.says("volume.code", "1");
    f.says("volume.err", "the engine is on fire");
    let (_engine, c) = f.open();
    for (group, why) in [("containers", "cannot read"), ("volumes", "on fire")] {
        f.wait(why, |ide| {
            rows(ide, c, group);
            ide.service_children(c, Some(&node(group)))
                .and_then(|l| l.error.clone())
                .is_some_and(|e| e.contains(why))
        });
    }
}
