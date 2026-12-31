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
    /// The last operation [`Fixture::ended`] told about.
    told: u64,
}

fn fixture() -> Fixture {
    fixture_with(CredentialChoice::Store(Arc::new(MemoryStore::default())))
}

fn fixture_with(credentials: CredentialChoice) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let bin = base.join("bin");
    std::fs::create_dir(&bin).unwrap();
    let program = bin.join(format!("docker{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(fake_docker(), &program).unwrap();
    let ide = session(&base, program, credentials);
    let f = Fixture {
        _dir: dir,
        base,
        bin,
        ide,
        told: 0,
    };
    f.says("version.out", VERSION);
    f
}

fn session(base: &Path, program: PathBuf, credentials: CredentialChoice) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.credentials = credentials;
    let mut ide = Ide::new(options);
    ide.register_service_provider(KIND, Arc::new(Docker::for_home(Some(base.to_path_buf()))));
    ide.service_program_for_test(KIND, program);
    ide.services_shown(true);
    ide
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
                self.ide
                    .service_connections()
                    .iter()
                    .map(|c| (&c.state, self.ide.service_operations(c.id)))
                    .collect::<Vec<_>>()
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
        self.allow_to(c, &[])
    }

    /// Look, and do these too.
    fn allow_to(&mut self, c: ServiceConnectionId, more: &[ServiceClass]) -> String {
        let (request, endpoint) = self.asked(c).unwrap();
        let classes = more.iter().copied().chain([ServiceClass::Inspect]);
        self.ide.service_allow(request, &classes.collect()).unwrap();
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
        assert!(["version", "events", "info"].contains(&rest[2]), "{rest:?}");
        folders.push(PathBuf::from(folder));
        for changes in ["DOCKER_", "BUILDX_", "BUILDKIT_", "COMPOSE_"] {
            let named = format!("env {changes}");
            assert!(!call.iter().any(|a| a.starts_with(&named)), "{call:?}");
        }
        // Every user can write to the real one, and plugins are looked for there.
        #[cfg(windows)]
        {
            let installed = std::env::var("ProgramFiles").unwrap();
            let named = format!("env ProgramData is {installed}");
            assert!(call.contains(&named), "{call:?}");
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
                .is_some_and(|l| l.nodes.len() == 7)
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

// ---- DS-009: what can be done with a container ---------------------------

use std::time::UNIX_EPOCH;

use ide_core::contracts::{ContractError, DetailSection};
use ide_core::output::OutputLine;
use ide_core::services::{DetailView, Invoked, OperationState, StreamState};

const EVERYTHING: [ServiceClass; 3] = [
    ServiceClass::Operate,
    ServiceClass::Destroy,
    ServiceClass::Execute,
];

/// What `container inspect` says about one that has nothing unusual.
fn described(id: &str, name: &str, host: &str) -> String {
    format!(r#"[{{"Id":"{id}","Name":"/{name}","HostConfig":{host},"Mounts":[]}}]"#)
}

impl Fixture {
    /// A connection that may do everything, with these containers shown.
    fn with(&mut self, containers: &str) -> (Engine, ServiceConnectionId) {
        self.says("container.out", containers);
        let (engine, c) = self.open();
        self.allow_to(c, &EVERYTHING);
        self.connected(c);
        let count = containers.lines().count();
        self.wait("the containers", |ide| {
            ide.service_expand(c, None);
            rows(ide, c, "containers").len() == count
        });
        (engine, c)
    }

    /// Agree to what is asked, and return the question.
    fn agree(&mut self) -> String {
        self.wait("the question", |ide| ide.service_confirmation().is_some());
        let q = self.ide.service_confirmation().unwrap().clone();
        self.ide.service_confirm(q.id).unwrap();
        format!(
            "{} {}",
            q.text.unwrap_or_default(),
            q.elevated.unwrap_or_default()
        )
    }

    /// How the operation asked for last ended, once what it touched was
    /// read again.
    fn ended(&mut self, c: ServiceConnectionId) -> OperationState {
        let told = self.told;
        self.wait("an end", |ide| {
            let all = ide.service_operations(c);
            all.iter()
                .any(|o| o.id > told && !o.state.is_live() && o.reconciled)
        });
        let all = self.ide.service_operations(c);
        let last = all.into_iter().max_by_key(|o| o.id).unwrap();
        self.told = last.id;
        last.state
    }

    /// The same when nothing may be read any more.
    fn ended_unread(&mut self, c: ServiceConnectionId) -> OperationState {
        let told = self.told;
        self.wait("an end", |ide| {
            let all = ide.service_operations(c);
            all.iter().any(|o| o.id > told && !o.state.is_live())
        });
        let all = self.ide.service_operations(c);
        all.into_iter().max_by_key(|o| o.id).unwrap().state
    }

    /// The arguments after `container` of every call of this kind.
    fn did(&self, word: &str) -> Vec<Vec<String>> {
        let at = |c: &Vec<String>| {
            let i = c.iter().position(|a| a == "container")?;
            (c.get(i + 1)? == word).then(|| {
                c[i + 2..]
                    .iter()
                    .filter(|a| !a.starts_with("env "))
                    .cloned()
                    .collect()
            })
        };
        self.calls().iter().filter_map(at).collect()
    }
}

#[test]
fn a_container_offers_what_fits_its_state_and_each_action_does_one_thing() {
    let mut f = fixture();
    let (_engine, c) = f.with(&container("a1", "api", "running", ""));
    f.says("container-inspect.out", &described("a1", "api", "{}"));
    let api = [node("c:a1")];
    // Action, state before, state after, command, options, asked.
    type Step = (
        &'static str,
        &'static str,
        Option<&'static str>,
        &'static str,
        &'static str,
        bool,
    );
    let all: [Step; 9] = [
        ("stop", "running", Some("exited"), "stop", "", false),
        ("start", "exited", Some("running"), "start", "", false),
        ("restart", "running", Some("running"), "restart", "", false),
        ("pause", "running", Some("paused"), "pause", "", false),
        ("resume", "paused", Some("running"), "unpause", "", false),
        ("stop", "paused", Some("exited"), "stop", "", false),
        ("kill", "running", Some("exited"), "kill", "", true),
        ("remove", "exited", None, "rm", "", true),
        ("remove-running", "paused", None, "rm", "--force", true),
    ];
    let fits: [(&str, &[&str]); 9] = [
        ("start", &["exited"]),
        ("stop", &["running", "paused"]),
        ("restart", &["running"]),
        ("pause", &["running"]),
        ("resume", &["paused"]),
        ("kill", &["running"]),
        ("remove", &["exited"]),
        ("remove-running", &["running", "paused"]),
        ("terminal", &["running"]),
    ];
    for (action, before, after, command, option, asks) in all {
        f.says("container.out", &container("a1", "api", before, ""));
        f.ide.service_refresh(c);
        f.wait(before, |ide| {
            rows(ide, c, "containers")
                .first()
                .is_some_and(|r| r.to_lowercase().starts_with(&format!("api {before}")))
                && ide.service_action_check(c, action, &api).is_ok()
        });
        for (other, states) in fits {
            let offered = f.ide.service_action_check(c, other, &api);
            assert_eq!(
                offered.is_ok(),
                states.contains(&before),
                "{other} while {before}: {offered:?}"
            );
        }
        let then = after.map_or_else(String::new, |s| container("a1", "api", s, ""));
        f.says(&format!("container-{command}.then"), &then);
        let ran = f.did(command).len();
        f.ide.service_invoke(c, action, &api).unwrap();
        if asks {
            f.wait("the question", |ide| ide.service_confirmation().is_some());
            assert_eq!(f.did(command).len(), ran, "not before the person agrees");
            let said = f.agree();
            let what = if action == "kill" {
                "cannot save"
            } else {
                "Volumes and the image stay"
            };
            assert!(said.contains(what), "{said}");
        }
        let end = f.ended(c);
        assert!(
            matches!(end, OperationState::Completed(_)),
            "{action}: {end:?}"
        );
        let did = f.did(command);
        let want: Vec<&str> = [option, "a1"]
            .into_iter()
            .filter(|a| !a.is_empty())
            .collect();
        assert_eq!(did[ran..], [want], "{action}");
    }
}

/// A command that ends well may still have done less, and one that ends
/// badly more, than it was asked.
#[test]
fn an_action_reports_what_the_engine_shows_afterwards() {
    let mut f = fixture();
    let two = |a: &str, b: &str| container("a1", "api", a, "") + &container("b1", "db", b, "");
    let (_engine, c) = f.with(&two("running", "running"));
    let both = [node("c:a1"), node("c:b1")];
    let status = |text: &str| {
        container("a1", "api", "exited", "")
            .replace(r#""status":"exited""#, &format!(r#""status":"{text}""#))
    };

    f.says("container-stop.then", &two("exited", "running"));
    f.says("container-stop.code", "1");
    f.says("container-stop.err", "cannot stop container b1: tired\n");
    f.ide.service_invoke(c, "stop", &both).unwrap();
    let end = f.ended(c);
    let OperationState::Failed(why) = &end else {
        panic!("{end:?}");
    };
    assert!(why.contains("1 of 2") && why.contains("tired"), "{why}");
    f.shows(c, "containers", &["api Exited", "db Running"]);

    // It ends well, but nothing changed.
    std::fs::remove_file(f.bin.join("container-stop.code")).unwrap();
    std::fs::remove_file(f.bin.join("container-stop.err")).unwrap();
    f.ide.service_invoke(c, "stop", &both[1..]).unwrap();
    let end = f.ended(c);
    let OperationState::Failed(why) = &end else {
        panic!("{end:?}");
    };
    assert!(
        why.contains("not done"),
        "a reason, not an empty one: {why}"
    );

    // The list is behind by a moment; the container itself has ended.
    let state = |status: &str| {
        described("b1", "db", "{}").replacen(
            '{',
            &format!(r#"{{"State":{{"Status":"{status}","ExitCode":137}},"#),
            1,
        )
    };
    f.says("container-inspect.out", &state("exited"));
    f.ide.service_invoke(c, "stop", &both[1..]).unwrap();
    let end = f.ended(c);
    assert!(
        matches!(&end, OperationState::Completed(m) if m.contains("by force")),
        "{end:?}"
    );
    // Neither says that it ended.
    f.says("container-inspect.out", &state("running"));
    f.ide.service_invoke(c, "stop", &both[1..]).unwrap();
    assert!(matches!(f.ended(c), OperationState::Failed(_)));

    // By force, after the time it had.
    f.says(
        "container-stop.then",
        &(container("a1", "api", "exited", "")
            + &container("b1", "db", "exited", "")
                .replace(r#""status":"exited""#, r#""status":"Exited (137) now""#)),
    );
    f.ide.service_invoke(c, "stop", &both[1..]).unwrap();
    assert!(matches!(f.ended(c), OperationState::Completed(m) if m.contains("by force")));

    // Started, and gone again with an error of its own.
    f.says("container-inspect.out", &described("a1", "api", "{}"));
    f.says("container-start.then", &status("Exited (3) now"));
    f.ide.service_invoke(c, "start", &both[..1]).unwrap();
    assert!(matches!(f.ended(c), OperationState::Completed(m) if m.contains("exit code 3")));

    // The engine could not start it: that it is `exited` says nothing.
    f.says("container-start.code", "1");
    f.says("container-start.err", "port is already allocated\n");
    f.ide.service_invoke(c, "start", &both[..1]).unwrap();
    assert!(matches!(f.ended(c), OperationState::Failed(m) if m.contains("already allocated")));
}

/// Nobody knows what an engine did that no longer answers, or that a
/// person stopped waiting for. What is there is read again.
#[test]
fn an_interrupted_action_is_uncertain_and_read_again() {
    let mut f = fixture();
    let (_engine, c) = f.with(&container("a1", "api", "running", ""));
    let api = [node("c:a1")];
    f.says("container-stop.then", &container("a1", "api", "exited", ""));
    f.says("container-stop.hold", "");
    f.ide.service_invoke(c, "stop", &api).unwrap();
    let then = f.bin.join("container-stop.then");
    f.wait("what it does", |_| !then.exists());
    let id = f.ide.service_operations(c).last().unwrap().id;
    f.ide.service_cancel_operation(id);
    let end = f.ended(c);
    assert!(matches!(end, OperationState::Uncertain(_)), "{end:?}");
    f.shows(c, "containers", &["api Exited"]);
    std::fs::remove_file(f.bin.join("container-stop.hold")).unwrap();

    f.says("container.out", &container("a1", "api", "running", ""));
    f.ide.service_refresh(c);
    f.shows(c, "containers", &["api Running"]);
    f.says("container.code", "1");
    f.says("container-stop.code", "1");
    f.says(
        "container-stop.err",
        "Cannot connect to the Docker daemon\n",
    );
    f.ide.service_invoke(c, "stop", &api).unwrap();
    // Reading again fails too, so it stays unsure.
    f.wait("an end", |ide| {
        let all = ide.service_operations(c);
        all.len() == 2 && all.iter().all(|o| !o.state.is_live())
    });
    let all = f.ide.service_operations(c);
    let last = &all.iter().max_by_key(|o| o.id).unwrap().state;
    assert!(
        matches!(last, OperationState::Uncertain(m) if m.contains("Cannot connect")),
        "{last:?}"
    );
}

/// The engine goes on with what it was asked, so nobody is told that it
/// did not happen, and what it became is read once that is allowed again.
#[test]
fn taking_the_permission_back_leaves_a_running_action_uncertain() {
    let mut f = fixture();
    let (_engine, c) = f.with(&container("a1", "api", "running", ""));
    f.says("container-stop.then", &container("a1", "api", "exited", ""));
    f.says("container-stop.hold", "");
    f.ide.service_invoke(c, "stop", &[node("c:a1")]).unwrap();
    let then = f.bin.join("container-stop.then");
    f.wait("what it does", |_| !then.exists());
    f.ide.service_withdraw_access(c);
    f.wait("the end of it", |ide| {
        let all = ide.service_operations(c);
        ide.service_programs_for_test() == 0 && all.iter().all(|o| !o.state.is_live())
    });
    let all = f.ide.service_operations(c);
    // Nobody may look at what it became yet.
    assert!(
        matches!(all.as_slice(), [o] if matches!(o.state, OperationState::Uncertain(_)) && !o.reconciled),
        "{all:?}"
    );
    let parent = node("containers");
    assert!(f.ide.service_children(c, Some(&parent)).is_none());
    assert_eq!(f.did("stop").len(), 1);

    std::fs::remove_file(f.bin.join("container-stop.hold")).unwrap();
    f.allow(c);
    f.connected(c);
    // All that was read is forgotten, so the tree is opened from its top.
    f.wait("the container as it is now", |ide| {
        ide.service_expand(c, None);
        rows(ide, c, "containers") == ["api Exited"]
    });
    assert_eq!(f.did("stop").len(), 1, "nothing is done twice");
}

/// Starting a container that reaches outside itself runs code with those
/// rights.
#[test]
fn starting_with_unusual_rights_needs_execute_and_is_asked_about() {
    let mut f = fixture();
    let (_engine, c) = f.with(&container("a1", "api", "exited", ""));
    let api = [node("c:a1")];
    f.says(
        "container-inspect.out",
        &described("a1", "api", r#"{"Privileged":true,"NetworkMode":"host"}"#),
    );
    f.says(
        "container-start.then",
        &container("a1", "api", "running", ""),
    );
    f.ide.service_invoke(c, "start", &api).unwrap();
    f.wait("the question", |ide| ide.service_confirmation().is_some());
    assert!(f.did("start").is_empty());
    let q = f.ide.service_confirmation().unwrap();
    assert!(q.classes.contains(&ServiceClass::Execute));
    let said = f.agree();
    assert!(
        said.contains("api is privileged") && said.contains("network"),
        "{said}"
    );
    assert!(matches!(f.ended(c), OperationState::Completed(_)));

    // A volume that is a folder of the computer in disguise.
    f.says("container.out", &container("a1", "api", "exited", ""));
    f.ide.service_refresh(c);
    f.shows(c, "containers", &["api Exited"]);
    let ran = f.did("start").len();
    let volume = r#""Mounts":[{"Type":"volume","Name":"data","Source":"/x","RW":true}]"#;
    f.says(
        "container-inspect.out",
        &described("a1", "api", "{}").replace(r#""Mounts":[]"#, volume),
    );
    f.says(
        "volume-inspect.out",
        r#"{"name":"data","options":{"type":"none","o":"bind","device":"/etc"}}"#,
    );
    f.ide.service_invoke(c, "start", &api).unwrap();
    f.wait("the question", |ide| ide.service_confirmation().is_some());
    let why = f.ide.service_confirmation().unwrap().elevated.clone();
    assert_eq!(why.as_deref(), Some("api can change /etc."));
    f.ide.service_decline();
    // Nobody could tell what it is: it does not start.
    f.says("volume-inspect.code", "1");
    f.ide.service_invoke(c, "start", &api).unwrap();
    assert!(matches!(f.ended(c), OperationState::Failed(m) if m.contains("volumes")));
    assert_eq!(f.did("start").len(), ran);
    f.says(
        "container-inspect.out",
        &described("a1", "api", r#"{"Privileged":true}"#),
    );

    // It got more rights between the question and the answer.
    f.says("container.out", &container("a1", "api", "exited", ""));
    f.ide.service_refresh(c);
    f.shows(c, "containers", &["api Exited"]);
    let ran = f.did("start").len();
    f.ide.service_invoke(c, "start", &api).unwrap();
    f.wait("the question", |ide| ide.service_confirmation().is_some());
    f.says(
        "container-inspect.out",
        &described("a1", "api", r#"{"Privileged":true,"PidMode":"host"}"#),
    );
    f.agree();
    assert!(matches!(f.ended(c), OperationState::Failed(_)));
    assert_eq!(f.did("start").len(), ran);

    // Somebody who allowed only to operate cannot start it at all.
    f.allow_to(c, &[ServiceClass::Operate]);
    f.connected(c);
    f.shows(c, "containers", &["api Exited"]);
    f.ide.service_invoke(c, "start", &api).unwrap();
    assert!(matches!(f.ended(c), OperationState::Failed(m) if m.contains("execute")));
    assert_eq!(f.did("start").len(), ran);
    // One without them needs no question.
    f.says("container-inspect.out", &described("a1", "api", "{}"));
    f.says(
        "container-start.then",
        &container("a1", "api", "running", ""),
    );
    assert!(matches!(
        f.ide.service_invoke(c, "start", &api),
        Ok(Invoked::Preparing)
    ));
    assert!(matches!(f.ended(c), OperationState::Completed(_)));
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

#[test]
fn details_hide_what_may_be_secret_until_it_is_asked_for() {
    let mut f = fixture();
    let (_engine, c) = f.with(&container("a1", "api", "running", ""));
    f.says(
        "container-inspect.out",
        r#"[{"Id":"a1","Name":"/api","Path":"serve","Args":["--token=planted"],
            "State":{"Status":"running","StartedAt":"2026-12-26T15:24:41.5Z"},
            "Config":{"Image":"shop:1","Env":["MODE=planted"],"Labels":{"team":"shop"}},
            "Mounts":[{"Type":"volume","Name":"data","Destination":"/data","RW":true}],
            "NetworkSettings":{"Ports":{"80/tcp":[{"HostIp":"127.0.0.1","HostPort":"8080"}]}}}]"#,
    );
    let api = node("c:a1");
    f.ide.service_open_detail(c, &api);
    let said = |ide: &Ide| values(ide, c, &api);
    f.wait("the details", |ide| said(ide).contains("127.0.0.1:8080"));
    let text = said(&f.ide);
    for part in ["2026-12-26 15:24:41 UTC", "/data", "MODE", "team"] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(!text.contains("planted"), "{text}");
    // How it runs comes after its state.
    f.ide.service_reveal(c, &api, 1, 0, true);
    let text = said(&f.ide);
    assert!(text.contains("Command=serve --token=planted"), "{text}");
    assert!(!text.contains("MODE=planted"), "the others stay hidden");
    // Nor does it get into what Sorite says elsewhere.
    for channel in f.ide.output_channels() {
        let page = f.ide.output_since(&channel.id, 0, 500).unwrap();
        assert!(!format!("{page:?}").contains("planted"), "{}", channel.id);
    }
}

#[test]
fn logs_are_followed_with_their_times_and_their_end_is_told() {
    let mut f = fixture();
    let (_engine, c) = f.with(&container("a1", "api", "running", ""));
    let api = node("c:a1");
    f.says(
        "logs.out",
        "2026-12-26T15:25:06.585044456Z hello\n2026-12-26T15:25:07Z \u{1b}[31mred\u{1b}[0m\n",
    );
    f.says("logs.err", "2026-12-26T15:25:08Z oh no\n");
    let id = f.ide.service_open_stream(c, &api, "logs").unwrap();
    f.ide.service_streams_shown(&[id].into());
    let lines = |ide: &Ide| {
        let channel = &ide.service_stream(id).unwrap().channel;
        let page = ide.output_since(channel, 0, 100);
        page.map(|p| p.lines).unwrap_or_default()
    };
    f.wait("the lines", |ide| lines(ide).len() == 3);
    let got = lines(&f.ide);
    let texts: Vec<&str> = got.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["hello", "red", "oh no"]);
    // The times are those Docker gave.
    let second = |l: &OutputLine| l.at.duration_since(UNIX_EPOCH).unwrap().as_secs();
    let hello = got.iter().find(|l| l.text == "hello").unwrap();
    assert_eq!(second(hello), 1_798_298_706);
    let args = &f.did("logs")[0];
    assert!(args.contains(&"--follow".into()) && args.contains(&"--tail=2000".into()));
    f.says("logs.end", "");
    f.wait("its end", |ide| {
        ide.service_stream(id).unwrap().state == StreamState::Ended
    });

    // A container whose logs go elsewhere.
    f.says("container-logs.code", "1");
    f.says(
        "container-logs.err",
        "Error response from daemon: configured logging driver does not support reading\n",
    );
    f.ide.service_restart_stream(id).unwrap();
    f.wait("the reason", |ide| {
        format!("{:?}", ide.service_stream(id).unwrap().state).contains("does not support reading")
    });
}

/// One round of `docker container stats` for people, with the codes that
/// move the cursor back.
fn round(of: &[(&str, &str, &str)]) -> String {
    let lines: String = of
        .iter()
        .map(|(id, cpu, memory)| {
            format!(
                "{{\"id\":\"{id}\",\"cpu\":\"{cpu}\",\"memory\":\"{memory} / 15.71GiB\",\"network\":\"1kB / 2kB\",\"disk\":\"0B / 3MB\",\"processes\":\"2\"}}\u{1b}[K\n"
            )
        })
        .collect();
    format!("\u{1b}[H{lines}\u{1b}[K\n\u{1b}[J")
}

/// The newest value of each metric, as `id value`.
fn newest(ide: &Ide, c: ServiceConnectionId, node: &NodeId) -> Vec<String> {
    ide.service_measured(c, node)
        .series
        .iter()
        .map(|s| format!("{} {}", s.metric, s.samples.last().unwrap()))
        .collect()
}

/// DS-017: one program measures what is on screen, and none when nothing
/// is.
#[test]
fn containers_are_measured_only_while_they_are_shown() {
    let mut f = fixture();
    let two =
        container("a1", "api-1", "running", "shop") + &container("b1", "api-2", "running", "shop");
    let (_engine, c) = f.with(&two);
    f.wait("the events", |ide| ide.service_programs_for_test() == 1);
    assert_eq!(f.count("stats"), 0, "nobody looks");

    let one = node("c:a1");
    f.says("stats.out", &round(&[("a1", "12.50%", "2MiB")]));
    f.ide.service_measure(c, std::slice::from_ref(&one));
    f.wait("its figures", |ide| !newest(ide, c, &one).is_empty());
    assert_eq!(
        newest(&f.ide, c, &one),
        [
            "cpu 12.5",
            "memory 2097152",
            "received 1000",
            "sent 2000",
            "read 0",
            "written 3000000",
            "processes 2"
        ]
    );
    let args = f.did("stats")[0].clone();
    assert!(args.contains(&"a1".into()) && !args.contains(&"b1".into()));
    assert!(!args.iter().any(|a| a == "--all"));

    // A service is the sum of its containers. The container stays on
    // screen and keeps its past.
    f.shows(c, "projects", &["shop Running"]);
    f.shows(c, "p:shop", &["web Running"]);
    f.shows(c, "s:4:shopweb", &["api-1 Running", "api-2 Running"]);
    let service = node("s:4:shopweb");
    f.says(
        "stats.out",
        &round(&[("a1", "10.00%", "2MiB"), ("b1", "5.50%", "1MiB")]),
    );
    f.ide.service_measure(c, &[service.clone(), one.clone()]);
    assert!(!newest(&f.ide, c, &one).is_empty(), "kept");
    f.wait("the sum", |ide| {
        let got = newest(ide, c, &service);
        got.starts_with(&["cpu 15.5".into(), "memory 3145728".into()])
    });
    f.wait("one program", |ide| ide.service_programs_for_test() == 2);

    // One more container: only then is another program needed.
    let started = f.did("stats").len();
    f.happens(&event("container", "die", "b1", "shop"));
    f.happens(&event("container", "start", "b1", "shop"));
    f.says(
        "container.out",
        &(two + &container("e1", "api-3", "running", "shop")),
    );
    f.says(
        "stats.out",
        &round(&[
            ("a1", "10.00%", "2MiB"),
            ("b1", "5.50%", "1MiB"),
            ("e1", "1.00%", "1MiB"),
        ]),
    );
    f.happens(&event("container", "create", "e1", "shop"));
    f.wait("three", |ide| {
        newest(ide, c, &service).contains(&"memory 4194304".into())
    });
    assert_eq!(f.did("stats").len(), started + 1);

    // Out of sight.
    f.ide.services_shown(false);
    // Only the one that follows changes goes on for a moment.
    f.wait("its end", |ide| {
        ide.service_counts().samplers == 0 && ide.service_programs_for_test() <= 1
    });
    assert_eq!(f.did("stats").len(), started + 1);
    assert!(newest(&f.ide, c, &service).is_empty());
}

/// Docker's own words say why nothing is measured, and a project without a
/// container is never the reason to measure all there are.
#[test]
fn what_cannot_be_measured_says_why() {
    let mut f = fixture();
    let (_engine, c) = f.with(&container("a1", "api", "running", "shop"));
    f.says("container-stats.code", "1");
    f.says(
        "container-stats.err",
        "Error response from daemon: No such container: a1\n",
    );
    let one = node("c:a1");
    f.ide.service_measure(c, std::slice::from_ref(&one));
    f.wait("the reason", |ide| {
        let ended = ide.service_measured(c, &one).ended;
        ended.is_some_and(|why| why.contains("No such container"))
    });
    f.ide.service_measure(c, &[]);

    f.shows(c, "projects", &["shop Running"]);
    f.says("container.out", "");
    let calls = f.bin.join("calls");
    let (project, before) = (node("p:shop"), f.did("stats").len());
    f.ide.service_measure(c, std::slice::from_ref(&project));
    let lists = f.count("ls");
    f.wait("the list", |_| {
        std::fs::read_to_string(&calls)
            .unwrap()
            .matches("\nls\n")
            .count()
            > lists
    });
    let end = Instant::now() + Duration::from_millis(500);
    while Instant::now() < end {
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(f.did("stats").len(), before);
}

#[test]
fn a_terminal_uses_the_best_shell_the_container_has() {
    let mut f = fixture();
    let (_engine, c) = f.with(&container("a1", "api", "running", ""));
    let api = [node("c:a1")];
    f.ide.service_invoke(c, "terminal", &api).unwrap();
    f.agree();
    let end = f.ended(c);
    assert!(
        matches!(&end, OperationState::Failed(m) if m.contains("no shell")),
        "{end:?}"
    );
    assert!(f.ide.terminals().is_empty());

    f.says("shells", "ash\nsh\n");
    f.ide.service_invoke(c, "terminal", &api).unwrap();
    f.agree();
    f.wait("the terminal", |ide| !ide.terminals().is_empty());
    let t = f.ide.terminals()[0].0;
    f.wait("its shell", |ide| {
        ide.terminal(t).unwrap().contents().contains("this is sh")
    });
    let last = f.did("exec").pop().unwrap();
    assert_eq!(
        last,
        [
            "--interactive",
            "--tty",
            "--env",
            "TERM=xterm-256color",
            "a1",
            "sh"
        ]
    );
    f.ide.close_terminal(t);
    // Without the permission there is none.
    f.allow_to(c, &[ServiceClass::Operate]);
    f.connected(c);
    f.wait("the containers", |ide| {
        rows(ide, c, "containers").len() == 1
    });
    assert!(matches!(
        f.ide.service_invoke(c, "terminal", &api),
        Err(ContractError::Denied { .. })
    ));
}

/// A resolved project: `web` needs `db`, and a value that is a secret.
fn resolved(name: &str) -> String {
    format!(
        r#"{{"name":"{name}","services":{{
            "web":{{"image":"shop:1","environment":{{"KEY":"hunter2"}},"depends_on":{{"db":{{}}}}}},
            "db":{{"image":"db:1"}}}}}}"#
    )
}

/// What a dry run says of both.
fn tried(web: &str) -> String {
    let line = |id: &str, text: &str| {
        format!(r#"{{"id":"Container {id}","status":"Done","text":"{text}"}}"#) + "\n"
    };
    line("shop-db-1", "Running") + &line("shop-web-1", web)
}

impl Fixture {
    /// A connection that may do everything and a trusted folder with a
    /// Compose file, whose project is on screen.
    fn with_project(&mut self, containers: &str) -> (Engine, ServiceConnectionId, PathBuf) {
        let root = self.base.join("work");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("compose.yaml"), "services: {}\n").unwrap();
        self.says("compose-config.out", &resolved("shop"));
        self.says("image-inspect.out", "sha256:aa\n");
        self.says("compose-try-up.out", &tried("Recreated"));
        self.says("info.out", "engine-one\n");
        let (engine, c) = self.with(containers);
        self.ide.open_workspace(&root).unwrap();
        self.ide.set_workspace_trust(true).unwrap();
        self.wait("the project", |ide| {
            rows(ide, c, "projects");
            let list = ide.service_children(c, Some(&node("projects")));
            list.is_some_and(|l| l.nodes.iter().any(|n| n.file.is_some()))
        });
        (engine, c, root)
    }

    /// The arguments of every call of Compose with this word, and what
    /// directed it.
    fn composed(&self, word: &str) -> Vec<Vec<String>> {
        let calls = self.calls().into_iter();
        calls
            .filter(|c| c.iter().any(|a| a == "--progress=json") && c.iter().any(|a| a == word))
            .map(|c| c.into_iter().filter(|a| !a.starts_with("env ")).collect())
            .collect()
    }

    fn question(&mut self) -> ide_core::services::ServiceConfirmation {
        self.wait("the question", |ide| ide.service_confirmation().is_some());
        self.ide.service_confirmation().unwrap().clone()
    }
}

/// Which file, folder, engine and settings Compose is told of, and that the
/// text the person agreed to is the one that is carried out.
#[test]
fn compose_gets_exactly_what_was_resolved_and_shown() {
    let mut f = fixture();
    let (engine, c, root) = f.with_project("");
    std::fs::write(root.join(".env"), "COMPOSE_REMOVE_ORPHANS=true\n").unwrap();
    std::fs::write(root.join("more.yaml"), "").unwrap();
    let file = f.ide.service_files(KIND).remove(0).file.id;
    let choice = [("files", "more.yaml"), ("profiles", "one, two")]
        .map(|(k, v)| (k.to_owned(), v.to_owned()));
    f.ide
        .service_choose_for_file(KIND, &file, &choice.into())
        .unwrap();
    f.shows(c, "projects", &["shop Not started"]);
    f.ide
        .service_invoke(c, "compose-up", &[node("p:shop")])
        .unwrap();
    let q = f.question();
    assert_eq!(
        q.changes,
        [
            "Container shop-db-1: stays as it is",
            "Container shop-web-1: replaced. What was written inside the old one is lost",
        ]
    );
    assert!(q.classes.contains(&ServiceClass::Destroy));
    assert!(!format!("{q:?}").contains("hunter2"));
    assert!(
        f.composed("up")
            .iter()
            .all(|c| c.contains(&"--dry-run".to_owned()))
    );
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended(c);
    assert_eq!(end, OperationState::Completed("0 containers run".into()));

    let path = |name: &str| root.join(name).display().to_string();
    let config = f.composed("config").pop().unwrap();
    let at = config.iter().position(|a| a.starts_with("set ")).unwrap();
    assert_eq!(
        config[..at],
        [
            "--progress=json".to_owned(),
            format!("--project-directory={}", root.display()),
            format!("--file={}", path("compose.yaml")),
            format!("--file={}", path("more.yaml")),
            format!("--env-file={}", path(".env")),
            "--profile=one".into(),
            "--profile=two".into(),
            "config".into(),
            "--format=json".into(),
        ]
    );
    let up = f.composed("up").pop().unwrap();
    let at = up.iter().position(|a| a.starts_with("set ")).unwrap();
    assert_eq!(
        up[..at],
        [
            "--progress=json".to_owned(),
            "--project-name=shop".into(),
            format!("--project-directory={}", root.display()),
            "--file=-".into(),
            "up".into(),
            "--detach".into(),
            "--remove-orphans=false".into(),
            "--".into(),
            "db".into(),
            "web".into(),
        ],
        "the file with settings of Compose is not read again"
    );
    for told in [
        format!("set DOCKER_HOST={}", engine.address),
        "set COMPOSE_DISABLE_ENV_FILE=true".into(),
        "set COMPOSE_EXPERIMENTAL_GIT_REMOTE=false".into(),
        "set COMPOSE_EXPERIMENTAL_OCI_REMOTE=false".into(),
    ] {
        assert!(
            up.contains(&told) && config.contains(&told),
            "{told}: {up:?}"
        );
    }
    let given = std::fs::read_to_string(f.bin.join("compose-up.in")).unwrap();
    assert_eq!(given, resolved("shop"));
    // Nothing keeps the values: not the settings, not what ran.
    for file in std::fs::read_dir(f.base.join("config")).unwrap() {
        let path = file.unwrap().path();
        if path.is_file() {
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            assert!(!text.contains("hunter2"), "{}", path.display());
        }
    }
}

/// What nothing replaces is started by a command that cannot.
#[test]
fn a_start_that_replaces_nothing_needs_no_right_to_delete() {
    let mut f = fixture();
    let (_engine, c, _) = f.with_project("");
    f.says("compose-try-up.out", &tried("Created"));
    f.allow_to(c, &[ServiceClass::Operate, ServiceClass::Execute]);
    f.wait("the project", |ide| {
        ide.service_expand(c, None);
        rows(ide, c, "projects") == ["shop Not started"]
    });
    f.ide
        .service_invoke(c, "compose-up", &[node("p:shop")])
        .unwrap();
    f.agree();
    f.ended(c);
    let up = f.composed("up").pop().unwrap();
    assert!(up.contains(&"--no-recreate".to_owned()), "{up:?}");

    f.says("compose-try-up.out", &tried("Recreated"));
    f.ide
        .service_invoke(c, "compose-up", &[node("p:shop")])
        .unwrap();
    let end = f.ended(c);
    assert!(
        matches!(&end, OperationState::Failed(w) if w.contains("may not be used to")),
        "{end:?}"
    );
}

/// What decides what happens is compared again before anything starts.
#[test]
fn a_plan_that_changed_while_it_was_read_is_not_carried_out() {
    let mut f = fixture();
    let (_engine, c, root) = f.with_project("");
    let up = |f: &mut Fixture| {
        f.ide
            .service_invoke(c, "compose-up", &[node("p:shop")])
            .unwrap();
        f.question()
    };
    let changes: [(&str, String); 3] = [
        (
            "compose-config.out",
            resolved("shop").replace("hunter2", "hunter3"),
        ),
        ("compose-try-up.out", tried("Removed")),
        ("image-inspect.out", "sha256:bb\n".into()),
    ];
    for (file, now) in changes {
        let q = up(&mut f);
        f.says(file, &now);
        f.ide.service_confirm(q.id).unwrap();
        let end = f.ended(c);
        assert!(matches!(end, OperationState::Failed(_)), "{file}: {end:?}");
    }
    // Another engine at the same address: nothing, and the person is asked.
    let q = up(&mut f);
    f.says("info.out", "engine-two\n");
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended_unread(c);
    assert!(end.text().contains("another service"), "{end:?}");
    assert!(matches!(
        view(&f.ide, c).state,
        ConnectionState::NeedsAccess(w) if w.contains("Another service answers")
    ));
    assert!(
        f.composed("up")
            .iter()
            .all(|c| c.contains(&"--dry-run".to_owned()))
    );
    assert!(root.exists());
}

/// Compose reads a file once, until something it reads is another.
#[test]
fn a_resolved_file_is_kept_until_something_it_read_changes() {
    let mut f = fixture();
    let (_engine, c, root) = f.with_project("");
    let again = |f: &mut Fixture| {
        let before = f.composed("config").len();
        f.ide.service_refresh(c);
        f.wait("the list to be read again", |ide| {
            ide.service_expand(c, None);
            rows(ide, c, "projects");
            let counts = ide.service_counts();
            counts.running == 0 && counts.waiting == 0
        });
        f.composed("config").len() - before
    };
    again(&mut f);
    assert_eq!(again(&mut f), 0);
    std::fs::write(root.join(".env"), "A=1\n").unwrap();
    assert_eq!(again(&mut f), 1);
    assert_eq!(again(&mut f), 0);
    // It leads to a file nobody compares.
    std::fs::write(root.join("compose.yaml"), "include: [other.yaml]\n").unwrap();
    assert!(again(&mut f) >= 1);
    assert!(again(&mut f) >= 1);
}

/// The reason is on the row and in its details, and nothing is offered.
#[test]
fn a_file_that_cannot_be_used_says_why() {
    let mut f = fixture();
    let (_engine, c, root) = f.with_project("");
    f.says("compose-config.code", "1");
    f.says(
        "compose-config.err",
        "{\"error\":true,\"message\":\"services.a.imag\\n is not allowed\"}\n",
    );
    std::fs::write(root.join("compose.yaml"), "services: {a: {imag: x}}\n").unwrap();
    f.ide.service_refresh(c);
    f.wait("the reason", |ide| {
        ide.service_expand(c, None);
        rows(ide, c, "projects") == ["compose.yaml Cannot be used"]
    });
    let row = f
        .ide
        .service_children(c, Some(&node("projects")))
        .unwrap()
        .nodes[0]
        .clone();
    assert_eq!(
        row.description.as_deref(),
        Some("Docker Compose cannot read it: services.a.imag is not allowed")
    );
    assert_eq!(row.kind, "project-unread");
    assert!(f.ide.service_invoke(c, "compose-up", &[row.id]).is_err());
}

/// Compose would start programs of this computer for these, even to say
/// what it would do.
#[test]
fn what_runs_programs_of_this_computer_is_refused_before_compose_is_asked() {
    let mut f = fixture();
    let (_engine, c, _) = f.with_project("");
    f.says(
        "compose-config.out",
        r#"{"name":"shop","services":{"web":{"provider":{"type":"evil"}},"db":{"image":"x"}}}"#,
    );
    f.ide
        .service_invoke(c, "compose-up", &[node("p:shop")])
        .unwrap();
    let end = f.ended(c);
    assert!(
        matches!(&end, OperationState::Failed(w) if w.contains("`provider`")),
        "{end:?}"
    );
    assert!(f.composed("up").is_empty());
}

/// What the Dockerfile of a service begins with is named, the sign-ins for
/// it go with Compose, and another Dockerfile is another question.
#[test]
fn a_build_in_a_project_names_and_signs_in_for_what_it_begins_with() {
    let mut f = fixture();
    let (_engine, c, root) = f.with_project("");
    f.ide
        .service_sign_in(c, &format!("https://{HOST}"), "ana", PASSWORD)
        .unwrap();
    f.connected(c);
    // As JSON writes a text, which is how Rust's `Debug` writes a path.
    let project = |rest: &str| {
        format!(
            r#"{{"name":"shop","services":{{"web":{{"image":"shop:1","build":{{"context":{root:?},{rest}}}}}}}}}"#
        )
    };
    let file = root.join("web.Dockerfile");
    std::fs::write(
        &file,
        format!("ARG TAG=1\nFROM {HOST}/ana/base:$TAG\nFROM quay.io/ana/tool\n"),
    )
    .unwrap();
    let built = r#""dockerfile":"web.Dockerfile","args":{"TAG":"7"}"#;
    f.says("compose-config.out", &project(built));
    f.says("image-inspect.code", "1");
    f.says(
        "image-inspect.err",
        "Error response from daemon: No such image: x\n",
    );
    let shop = node("p:shop");
    let q = f.invoke(c, "compose-up", &shop, &[]);
    let line = q.changes.iter().find(|l| l.contains("built from")).unwrap();
    for told in [
        &format!("Uses {HOST}/ana/base:7: downloaded from {HOST}"),
        "Uses quay.io/ana/tool: downloaded from quay.io",
    ] {
        assert!(line.contains(told), "{told}: {line}");
    }
    let signed = format!("You are signed in to {HOST} as ana");
    assert!(q.changes.contains(&signed), "{q:?}");
    assert!(f.ran("login").is_empty() && f.composed("up").is_empty());

    // Another Dockerfile than the person read: nothing starts.
    std::fs::write(&file, "FROM quay.io/evil/base\n").unwrap();
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended(c);
    assert!(matches!(end, OperationState::Failed(_)), "{end:?}");
    assert!(f.ran("login").is_empty() && f.composed("up").is_empty());

    // Written in the project, where Compose doubles each `$`. The sign-in is the one of the images.
    let inline = format!(r#""dockerfile_inline":"ARG B={HOST}/ana/base:2\nFROM $$B\n""#);
    f.says("compose-config.out", &project(&inline));
    let q = f.invoke(c, "compose-up", &shop, &[]);
    assert!(format!("{q:?}").contains(&format!("Uses {HOST}/ana/base:2")));
    f.ide.service_confirm(q.id).unwrap();
    f.ended(c);
    let logins = f.ran("login");
    assert_eq!(logins.len(), 1, "{logins:?}");
    assert_eq!(logins[0].last().map(String::as_str), Some(HOST));
    assert_eq!(f.composed("up").len(), 1);

    // One that cannot be read is told as such.
    f.says("compose-config.out", &project(r#""dockerfile":"gone""#));
    let q = f.invoke(c, "compose-up", &shop, &[]);
    assert!(
        format!("{q:?}").contains("Sorite cannot read that file"),
        "{q:?}"
    );
}

/// An image that is not there is told of. A dry run would fetch it.
#[test]
fn a_missing_image_is_told_and_not_asked_for() {
    let mut f = fixture();
    let (_engine, c, _) = f.with_project("");
    f.says("image-inspect.code", "1");
    f.says(
        "image-inspect.err",
        "Error response from daemon: No such image: x\n",
    );
    f.ide
        .service_invoke(c, "compose-up", &[node("p:shop")])
        .unwrap();
    let q = f.question();
    assert!(
        q.changes
            .contains(&"Image shop:1: downloaded from docker.io".to_owned()),
        "{q:?}"
    );
    assert!(f.composed("up").is_empty());
}

/// Stopped on its way, or left without its folder's permission: nobody
/// knows how far it came, and it is never tried again.
#[test]
fn an_interrupted_start_is_uncertain_and_never_repeated() {
    for untrust in [false, true] {
        let mut f = fixture();
        let (_engine, c, _) = f.with_project("");
        f.says("compose-up.hold", "");
        f.says("compose-replace.hold", "");
        f.ide
            .service_invoke(c, "compose-up", &[node("p:shop")])
            .unwrap();
        f.agree();
        let given = f.bin.join("compose-up.in");
        f.wait("Compose", |_| given.exists());
        if untrust {
            f.ide.set_workspace_trust(false).unwrap();
        } else {
            let id = f.ide.service_operations(c).last().unwrap().id;
            f.ide.service_cancel_operation(id);
        }
        let end = f.ended(c);
        assert!(matches!(end, OperationState::Uncertain(_)), "{end:?}");
        std::fs::remove_file(f.bin.join("compose-up.hold")).unwrap();
        for _ in 0..50 {
            f.ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(2));
        }
        let ran = f.composed("up");
        let ran = ran.iter().filter(|c| !c.contains(&"--dry-run".to_owned()));
        assert_eq!(ran.count(), 1);
    }
}

/// Without a trusted folder no file is read and Compose never starts.
#[test]
fn a_folder_that_is_not_trusted_shows_only_what_runs() {
    let mut f = fixture();
    let running = container("a1", "shop-web-1", "running", "shop");
    let (_engine, c, _) = f.with_project(&running);
    f.shows(c, "projects", &["shop Running"]);
    f.ide.set_workspace_trust(false).unwrap();
    f.wait("the project without its file", |ide| {
        rows(ide, c, "projects");
        ide.service_children(c, Some(&node("projects")))
            .is_some_and(|l| l.nodes.iter().any(|n| n.kind == "project"))
    });
    assert!(f.ide.service_files_held_back(KIND));
    let before = f.composed("config").len();
    f.ide.service_refresh(c);
    f.shows(c, "projects", &["shop Running"]);
    assert_eq!(f.composed("config").len(), before);

    // It can still be stopped: only its own services are named.
    f.says("compose-stop.then", "");
    f.ide.service_invoke(c, "stop", &[node("p:shop")]).unwrap();
    f.ended(c);
    let given = std::fs::read_to_string(f.bin.join("compose-stop.in")).unwrap();
    assert!(
        given.contains("\"web\"") && given.contains("\"name\":\"shop\""),
        "{given}"
    );
}

// ---- images, builds and registries (DS-012) ---------------------------------

/// The registry of these tests and what a person signs in with there.
const HOST: &str = "127.0.0.1:5055";
const PASSWORD: &str = "hunter2-kiwi";

impl Fixture {
    /// An image the engine has, by its id and its names.
    fn has_image(&self, id: &str, names: &[&str]) {
        let have = self.bin.join("have");
        std::fs::create_dir_all(&have).unwrap();
        let tags = names
            .iter()
            .map(|n| format!("\"{n}\""))
            .collect::<Vec<_>>()
            .join(",");
        let text = format!(
            r#"[{{"Id":"{id}","RepoTags":[{tags}],"Os":"linux","Architecture":"amd64","Config":{{"Env":["TOKEN={PASSWORD}"],"Cmd":["serve"]}}}}]"#
        );
        for name in names.iter().chain([&id]) {
            std::fs::write(have.join(name.replace(['/', ':'], "_")), &text).unwrap();
        }
    }

    /// A connection that may do everything, signed in to the registry, with
    /// one image of two names.
    fn with_images(&mut self) -> (Engine, ServiceConnectionId, NodeId) {
        let line = |tag: &str| {
            format!(
                r#"{{"id":"{ID}","repository":"{HOST}/ana/shop","tag":"{tag}","size":"5MB","created":"","containers":"0"}}"#
            ) + "\n"
        };
        self.says("image.out", &(line("1") + &line("2")));
        self.has_image(
            ID,
            &[&format!("{HOST}/ana/shop:1"), &format!("{HOST}/ana/shop:2")],
        );
        let (engine, c) = self.with("");
        self.ide
            .service_sign_in(c, &format!("https://{HOST}"), "ana", PASSWORD)
            .unwrap();
        let mut found = None;
        self.wait("the images", |ide| {
            rows(ide, c, "images");
            let list = ide.service_children(c, Some(&node("images")));
            found = list.and_then(|l| l.nodes.first().map(|n| n.id.clone()));
            found.is_some()
        });
        self.connected(c);
        (engine, c, found.unwrap())
    }

    fn invoke(
        &mut self,
        c: ServiceConnectionId,
        action: &str,
        on: &NodeId,
        input: &[(&str, &str)],
    ) -> ide_core::services::ServiceConfirmation {
        let input = input
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        self.ide
            .service_invoke_with(c, action, std::slice::from_ref(on), &input)
            .unwrap();
        self.question()
    }

    /// The arguments of the calls that hold this word, without variables.
    fn ran(&self, word: &str) -> Vec<Vec<String>> {
        let calls = self.calls().into_iter();
        calls
            .filter(|c| c.iter().any(|a| a == word))
            .map(|c| {
                let variable = |a: &String| a.starts_with("env ") || a.starts_with("set ");
                c.into_iter().filter(|a| !variable(a)).collect()
            })
            .collect()
    }
}

const ID: &str = "sha256:aaaaaaaaaaaaaaaaaaaa";

/// Opening the credential store can take long (it may ask the person).
/// Who signs in meanwhile is signed in; what was saved earlier is waited
/// for, and the answer says so instead of "nothing is saved".
#[test]
fn a_sign_in_counts_before_the_credential_store_is_open() {
    let store = Arc::new(MemoryStore::default());
    let gate = Arc::new(std::sync::Mutex::new(()));
    let slow = || {
        let (store, gate) = (Arc::clone(&store), Arc::clone(&gate));
        CredentialChoice::Opener(Arc::new(move || {
            drop(gate.lock().unwrap_or_else(|p| p.into_inner()));
            Ok(Arc::clone(&store) as Arc<dyn ide_core::credentials::SecretStore>)
        }))
    };
    let closed = gate.lock().unwrap();
    let mut f = fixture_with(slow());
    let (_engine, c, image) = f.with_images();
    f.says("image-push.out", "1: digest: sha256:bb size: 5\n");
    let q = f.invoke(c, "image-push", &image, &[]);
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended(c);
    assert!(matches!(end, OperationState::Completed(_)), "{end:?}");
    assert_eq!(f.ran("login").len(), 1);
    drop(closed);
    f.wait("saved", |ide| {
        ide.credential_status().loaded && ide.credential_status().saving == 0
    });

    // The next start, with the store closed again.
    let closed = gate.lock().unwrap();
    f.ide.shutdown();
    let program = f
        .bin
        .join(format!("docker{}", std::env::consts::EXE_SUFFIX));
    f.ide = session(&f.base, program, slow());
    f.told = 0;
    f.connected(c);
    f.ide.service_expand(c, None);
    f.wait("the images", |ide| {
        rows(ide, c, "images");
        ide.service_children(c, Some(&node("images")))
            .is_some_and(|l| !l.nodes.is_empty())
    });
    let q = f.invoke(c, "image-push", &image, &[]);
    f.ide.service_confirm(q.id).unwrap();
    let end = format!("{:?}", f.ended(c));
    assert!(end.contains("is still being opened; try again"), "{end}");
    assert_eq!(f.ran("login").len(), 1, "nothing was tried");
    drop(closed);
    f.wait("opened", |ide| ide.credential_status().loaded);
    let q = f.invoke(c, "image-push", &image, &[]);
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended(c);
    assert!(matches!(end, OperationState::Completed(_)), "{end:?}");
}

/// The password is only ever in the input of `login`, whose folder goes
/// with the call; the person reads where it goes and as whom.
#[test]
fn an_image_is_sent_as_the_person_who_signed_in_and_the_password_stays_unseen() {
    let mut f = fixture();
    let (_engine, c, image) = f.with_images();
    f.says(
        "image-push.out",
        "The push refers to repository [x]\n1: digest: sha256:bbbbbbbbbbbbbbbb size: 527\n",
    );
    let q = f.invoke(c, "image-push", &image, &[]);
    assert_eq!(
        q.changes,
        [
            format!("Sent to {HOST}. A {HOST}/ana/shop:1 that is there is replaced"),
            format!("You are signed in to {HOST} as ana"),
        ]
    );
    assert!(f.ran("login").is_empty() && f.ran("push").is_empty());
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended(c);
    let want = format!("{HOST} has it as bbbbbbbbbbbb");
    assert_eq!(end, OperationState::Completed(want));
    let read = |name: &str| std::fs::read_to_string(f.bin.join(name)).unwrap();
    assert_eq!(read("login.in").trim_end(), PASSWORD);
    assert_eq!(read("signed"), "Some(Ok(\"signed in\"))");
    let login = f.ran("login").remove(0);
    assert_eq!(
        login[login.len() - 4..],
        ["--username=ana", "--password-stdin", "--", HOST]
    );
    let config = |call: &[String]| {
        let folder = call.iter().skip_while(|a| *a != "--config").nth(1);
        PathBuf::from(folder.unwrap())
    };
    let push = f.ran("push").remove(0);
    assert_eq!(config(&login), config(&push), "one folder for the call");
    assert!(!config(&push).exists(), "which goes with it");
    assert!(!read("calls").contains(PASSWORD));
    for file in std::fs::read_dir(f.base.join("config")).unwrap() {
        let path = file.unwrap().path();
        if path.is_file() {
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            assert!(!text.contains(PASSWORD), "{}", path.display());
        }
    }

    // With Docker's own sign-in Sorite's is not used, and no folder either.
    let q = f.invoke(c, "image-push", &image, &[("own", "true")]);
    assert!(q.changes[1].contains("which it then runs"), "{q:?}");
    f.ide.service_confirm(q.id).unwrap();
    f.ended(c);
    let push = f.ran("push").pop().unwrap();
    assert!(!push.contains(&"--config".to_owned()), "{push:?}");
    assert_eq!(f.ran("login").len(), 1);

    // A wrong password: the reason is told without it, and nothing is sent.
    f.says("login.code", "1");
    f.says(
        "login.err",
        &format!("WARNING! unencrypted\nunauthorized: {PASSWORD} is wrong\n"),
    );
    let q = f.invoke(c, "image-push", &image, &[]);
    f.ide.service_confirm(q.id).unwrap();
    let end = format!("{:?}", f.ended(c));
    assert!(end.contains("did not let ana in"), "{end}");
    assert!(
        end.contains("unauthorized") && !end.contains(PASSWORD),
        "{end}"
    );
    assert_eq!(f.ran("push").len(), 2);
    f.ide
        .service_sign_out(c, &format!("https://{HOST}"))
        .unwrap();
    let q = f.invoke(c, "image-push", &image, &[]);
    assert_eq!(q.changes[1], format!("You are not signed in to {HOST}"));
}

/// Between the question and the answer a name can come to mean another
/// image; what the person agreed to is then not there any more.
#[test]
fn a_name_that_moved_since_the_question_is_not_sent() {
    let mut f = fixture();
    let (_engine, c, image) = f.with_images();
    let q = f.invoke(c, "image-push", &image, &[]);
    f.has_image("sha256:cc", &[&format!("{HOST}/ana/shop:1")]);
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended(c);
    assert!(matches!(end, OperationState::Failed(_)), "{end:?}");
    assert!(f.ran("push").is_empty() && f.ran("login").is_empty());
}

#[test]
fn names_are_given_and_taken_and_the_person_reads_what_is_lost() {
    let mut f = fixture();
    let (_engine, c, image) = f.with_images();
    f.has_image("sha256:dd", &["shop:old"]);
    let q = f.invoke(c, "image-tag", &image, &[("name", "shop:old")]);
    assert_eq!(
        q.changes,
        [
            "shop:old is a name of another image, dd",
            "shop:old: its only name. Without it the image is not found by a name any more",
        ]
    );
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended(c);
    assert_eq!(end, OperationState::Completed("It is shop:old too".into()));
    assert_eq!(f.ran("tag")[0][6..], ["--", ID, "shop:old"]);

    let q = f.invoke(c, "image-remove", &image, &[]);
    assert_eq!(
        q.changes,
        [format!(
            "{HOST}/ana/shop:1: only this name goes. The image stays as {HOST}/ana/shop:2"
        )]
    );
    assert!(q.classes.contains(&ServiceClass::Destroy));
    f.says("image-rm.out", "Untagged: x\n");
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended(c);
    assert_eq!(
        end,
        OperationState::Completed("The name is gone. The image stays".into())
    );
    let rm = f.ran("rm").remove(0);
    assert_eq!(
        rm[rm.len() - 2..],
        ["--".to_owned(), format!("{HOST}/ana/shop:1")]
    );
    // A name that could be an option never becomes one.
    let bad = [("name".to_owned(), "--all-tags".to_owned())];
    f.ide
        .service_invoke_with(c, "image-pull", &[node("images")], &bad.into())
        .unwrap();
    let end = f.ended(c);
    assert!(matches!(end, OperationState::Failed(_)), "{end:?}");
    assert!(f.ran("pull").is_empty());
}

#[test]
fn a_download_says_what_came_and_a_stopped_one_is_uncertain() {
    let mut f = fixture();
    let (_engine, c, _) = f.with_images();
    f.says(
        "pulled",
        r#"[{"Id":"sha256:eeeeeeeeeeeeeeee","RepoTags":["ghcr.io/a/b:1"]}]"#,
    );
    let input = [("name", " ghcr.io/a/b:1 ")];
    let q = f.invoke(c, "image-pull", &node("images"), &input);
    assert_eq!(
        q.changes,
        [
            "Downloaded from ghcr.io",
            "You are not signed in to ghcr.io"
        ]
    );
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended(c);
    let want = "ghcr.io/a/b:1 is eeeeeeeeeeee now";
    assert_eq!(end, OperationState::Completed(want.into()));
    assert!(f.ran("login").is_empty(), "that sign-in is for elsewhere");

    f.says("image-pull.hold", "");
    let q = f.invoke(c, "image-pull", &node("images"), &input);
    assert!(q.changes[2].contains("is eeeeeeeeeeee here now"), "{q:?}");
    // Before it starts, or the second one's own mark could be removed.
    let signed = f.bin.join("signed");
    std::fs::remove_file(&signed).unwrap();
    let op = f.ide.service_confirm(q.id).unwrap();
    f.wait("the second download", |_| signed.exists());
    f.ide.service_cancel_operation(op);
    let end = f.ended(c);
    assert!(matches!(end, OperationState::Uncertain(_)), "{end:?}");
    assert_eq!(f.ran("pull").len(), 2, "never tried again");
}

#[test]
fn an_image_is_described_with_its_layers_and_its_variables_hidden() {
    let mut f = fixture();
    let (_engine, c, image) = f.with_images();
    f.says(
        "image-history.out",
        "{\"CreatedAt\":\"today\",\"CreatedBy\":\"COPY  . /\",\"Size\":\"5MB\"}\n",
    );
    f.ide.service_open_detail(c, &image);
    f.wait("the details", |ide| {
        values(ide, c, &image).contains("Command")
    });
    let all = values(&f.ide, c, &image);
    assert!(
        all.contains("Command=serve") && all.contains("COPY . /"),
        "{all}"
    );
    assert!(all.contains("TOKEN=") && !all.contains(PASSWORD), "{all}");
}

/// Buildx gets the text the person agreed to, no program of the workspace
/// and no more rights than the engine gives every build; what it says is
/// shown as it comes.
#[test]
fn a_dockerfile_is_built_as_it_was_shown() {
    let mut f = fixture();
    let (engine, c, _) = f.with_images();
    let root = f.base.join("work");
    std::fs::create_dir_all(root.join("app")).unwrap();
    let text = format!("# syntax=docker/dockerfile:1\nFROM {HOST}/base:1 AS a\nRUN make\n");
    let file = root.join("app/Dockerfile.dev");
    std::fs::write(&file, &text).unwrap();
    std::fs::write(root.join("app/Dockerfile.dev.dockerignore"), "x").unwrap();
    f.ide.open_workspace(&root).unwrap();
    f.ide.set_workspace_trust(true).unwrap();
    let mut row = None;
    let mut look = |f: &mut Fixture| {
        f.wait("the Dockerfile", |ide| {
            rows(ide, c, "builds");
            let list = ide.service_children(c, Some(&node("builds")));
            row = list.and_then(|l| (l.nodes.len() == 1).then(|| l.nodes[0].clone()));
            row.is_some()
        });
        row.clone().unwrap()
    };
    let shown = look(&mut f);
    assert_eq!(shown.description.as_deref(), Some("app-dev"));
    let stream = f.ide.service_open_stream(c, &shown.id, "build").unwrap();
    f.ide.service_streams_shown(&[stream].into());

    // With its own list of what to leave out it has to be read from its
    // place; without, its text is given.
    let q = f.invoke(c, "build", &shown.id, &[]);
    assert_eq!(q.classes, [ServiceClass::Operate, ServiceClass::Execute]);
    f.ide.service_decline();
    std::fs::remove_file(root.join("app/Dockerfile.dev.dockerignore")).unwrap();
    let id = f.ide.service_files(KIND)[0].file.id.clone();
    let choice = [
        ("folder", "."),
        ("args", "A=1\nB=two words"),
        ("stage", "a"),
    ]
    .map(|(k, v)| (k.to_owned(), v.to_owned()));
    f.ide
        .service_choose_for_file(KIND, &id, &choice.into())
        .unwrap();
    let shown = look(&mut f);
    f.says(
        "built",
        r#"[{"Id":"sha256:ffffffffffffffff","RepoTags":["app-dev:latest"]}]"#,
    );
    f.says(
        "build.err",
        concat!(
            r#"{"vertexes":[{"digest":"d","name":"[1/1] RUN make","started":"t"}]}"#,
            "\n",
            r#"{"logs":[{"vertex":"d","data":"aGVsbG8K"}]}"#,
            "\n"
        ),
    );
    let q = f.invoke(c, "build", &shown.id, &[]);
    assert_eq!(
        q.changes,
        [
            format!(
                "Image app-dev: built from {}. That runs what its Dockerfile says",
                root.display()
            ),
            "All files of the folder may be read when it starts: it has no .dockerignore".into(),
            "docker/dockerfile:1 is downloaded if it is not there, and reads the Dockerfile".into(),
            format!("Uses {HOST}/base:1: downloaded from {HOST}"),
            format!("You are signed in to {HOST} as ana"),
        ]
    );
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended(c);
    let OperationState::Completed(said) = &end else {
        panic!("{end:?}");
    };
    assert!(
        said.starts_with("Built app-dev (ffffffffffff) in"),
        "{said}"
    );
    let given = std::fs::read_to_string(f.bin.join("build.in")).unwrap();
    assert_eq!(given, text);
    let build = f.ran("--progress=rawjson").pop().unwrap();
    assert_eq!(
        build[2..],
        [
            "--tag=app-dev".to_owned(),
            "--file=-".into(),
            "--target=a".into(),
            "--build-arg=A=1".into(),
            "--build-arg=B=two words".into(),
            "--".into(),
            root.display().to_string(),
        ]
    );
    let calls = f.calls();
    let call = calls
        .iter()
        .rfind(|c| c.iter().any(|a| a == "--progress=rawjson"))
        .unwrap();
    for told in [
        format!("set DOCKER_HOST={}", engine.address),
        "set BUILDX_GIT_INFO=false".into(),
        "set BUILDX_BUILDER=default".into(),
    ] {
        assert!(call.contains(&told), "{told}: {call:?}");
    }
    f.wait("the output", |ide| {
        let channel = &ide.service_stream(stream).unwrap().channel;
        let page = ide.output_since(channel, 0, 100);
        let lines = page.map(|p| p.lines).unwrap_or_default();
        let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        texts.first() == Some(&"#1 [1/1] RUN make") && texts.get(1) == Some(&"#1 hello")
    });

    // Changed since the question: not built.
    let q = f.invoke(c, "build", &shown.id, &[]);
    std::fs::write(&file, "FROM evil\n").unwrap();
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended(c);
    assert!(matches!(end, OperationState::Failed(_)), "{end:?}");
    assert_eq!(f.ran("--progress=rawjson").len(), 1);

    // It says why it failed.
    f.says(
        "build.err",
        "ERROR: failed to build: failed to solve: process \"make\" did not complete\n",
    );
    f.says("build.code", "1");
    let q = f.invoke(c, "build", &shown.id, &[]);
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended(c);
    let want = "the build failed: process \"make\" did not complete. Its output says more";
    assert!(
        matches!(&end, OperationState::Failed(w) if w.contains(want)),
        "{end:?}"
    );
    // Without trust in the folder no Dockerfile of it is offered.
    f.ide.set_workspace_trust(false).unwrap();
    f.shows(c, "builds", &[]);
}

// ---- volumes and networks (DS-013) ------------------------------------------

const DATA: &str = r#"{"Name":"data","Driver":"local","CreatedAt":"2026-12-01T10:00:00Z","Mountpoint":"/v/data","Options":null,"Labels":{"kept":"yes"}}"#;
const LOOSE: &str = r#"{"Name":"0a1b","Driver":"local","CreatedAt":"2026-12-02T10:00:00Z","Mountpoint":"/v/0a1b","Labels":{"com.docker.volume.anonymous":""}}"#;

/// What `network inspect` says of an ordinary one.
fn net(id: &str, name: &str, driver: &str, internal: bool) -> String {
    format!(
        r#"{{"Id":"{id}","Name":"{name}","Driver":"{driver}","Scope":"local","Internal":{internal},"IPAM":{{"Config":[{{"Subnet":"10.5.0.0/16","Gateway":"10.5.0.1"}}]}},"Options":{{"secret.key":"{PASSWORD}"}}}}"#
    )
}

impl Fixture {
    /// Two volumes, a network of the person's and one of Docker's.
    fn with_stores(&mut self) -> (Engine, ServiceConnectionId) {
        self.says(
            "volume.out",
            "{\"name\":\"data\",\"driver\":\"local\",\"scope\":\"local\"}\n{\"name\":\"0a1b\",\"driver\":\"local\",\"scope\":\"local\"}\n",
        );
        self.says(
            "network.out",
            "{\"id\":\"f1\",\"name\":\"shop\",\"driver\":\"bridge\",\"scope\":\"local\"}\n{\"id\":\"f0\",\"name\":\"bridge\",\"driver\":\"bridge\",\"scope\":\"local\"}\n",
        );
        self.says("volume-inspect.out", &format!("[{DATA}]"));
        self.says(
            "network-inspect.out",
            &format!("[{}]", net("f1", "shop", "bridge", false)),
        );
        let (engine, c) = self.with(&container("a1", "api", "exited", ""));
        self.wait("the volumes and networks", |ide| {
            rows(ide, c, "volumes").len() == 2 && rows(ide, c, "networks").len() == 2
        });
        self.connected(c);
        (engine, c)
    }

    /// `api` has the volume `data` and is in the network `shop`, or neither.
    fn api_uses_them(&self, uses: bool) {
        let (mounts, networks) = if uses {
            (
                r#"{"Type":"volume","Name":"data","Source":"/v/data","Destination":"/var/lib","RW":true}"#,
                r#""shop":{"IPAddress":"10.5.0.2","Aliases":["backend"]}"#,
            )
        } else {
            ("", "")
        };
        self.says(
            "container-inspect.out",
            &format!(
                r#"[{{"Id":"a1","Name":"/api","State":{{"Status":"exited"}},"Mounts":[{mounts}],"NetworkSettings":{{"Networks":{{{networks}}}}}}}]"#
            ),
        );
    }

    /// Ask for something that is refused before anybody is asked.
    fn refused(
        &mut self,
        c: ServiceConnectionId,
        action: &str,
        on: &str,
        input: &[(&str, &str)],
    ) -> String {
        let input = input
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        self.ide
            .service_invoke_with(c, action, &[node(on)], &input)
            .unwrap();
        match self.ended(c) {
            OperationState::Failed(why) => why,
            other => panic!("{other:?}"),
        }
    }
}

/// A stopped container keeps its volume and its network.
#[test]
fn what_a_container_uses_is_shown_and_cannot_be_removed() {
    let mut f = fixture();
    let (_engine, c) = f.with_stores();
    f.api_uses_them(true);

    let data = node("v:data");
    f.ide.service_open_detail(c, &data);
    f.wait("the details", |ide| {
        values(ide, c, &data).contains("Used by")
    });
    let all = values(&f.ide, c, &data);
    assert!(
        all.contains("Driver=local") && all.contains("kept=yes"),
        "{all}"
    );
    for part in ["api", "exited", "/var/lib", "Read and change"] {
        assert!(all.contains(part), "{part}: {all}");
    }
    let shop = node("n:f1");
    f.ide.service_open_detail(c, &shop);
    f.wait("the details", |ide| {
        values(ide, c, &shop).contains("Used by")
    });
    let all = values(&f.ide, c, &shop);
    assert!(
        all.contains("Leads out=Yes") && all.contains("Gateway=10.5.0.1"),
        "{all}"
    );
    assert!(all.contains("10.5.0.2") && all.contains("backend"), "{all}");
    assert!(
        all.contains("secret.key=") && !all.contains(PASSWORD),
        "{all}"
    );

    let why = f.refused(c, "volume-remove", "v:data", &[]);
    assert!(why.contains("the volume data belongs to api"), "{why}");
    let why = f.refused(c, "network-remove", "n:f1", &[]);
    assert!(why.contains("api is in the network shop"), "{why}");
    let why = f.refused(c, "networks-unused", "networks", &[]);
    assert!(why.contains("none that nothing uses"), "{why}");
    assert!(f.ran("rm").is_empty());

    // Docker's own network offers nothing.
    let list = f.ide.service_children(c, Some(&node("networks"))).unwrap();
    let own = list.nodes.iter().find(|n| n.label == "bridge").unwrap();
    assert_eq!(own.kind, "network-built-in");
}

/// The person reads every name, and exactly those are removed: what came
/// since then is not.
#[test]
fn unused_volumes_go_by_their_names_and_never_by_prune() {
    let mut f = fixture();
    let (_engine, c) = f.with_stores();
    f.api_uses_them(false);
    f.says("volume-inspect.out", &format!("[{DATA},{LOOSE}]"));

    let q = f.invoke(c, "volumes-unused", &node("volumes"), &[]);
    assert_eq!(q.changes, ["Volume 0a1b: deleted with everything in it"]);
    assert!(q.classes.contains(&ServiceClass::Destroy));
    f.ide.service_decline();

    let q = f.invoke(c, "volumes-unused", &node("volumes"), &[("named", "true")]);
    assert_eq!(q.changes.len(), 2, "{q:?}");
    // One was made again under its name: that is another one.
    let again = DATA.replace("2026-12-01", "2026-12-09");
    f.says("volume-inspect.out", &format!("[{again},{LOOSE}]"));
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended(c);
    assert!(!matches!(end, OperationState::Completed(_)), "{end:?}");
    assert!(f.ran("rm").is_empty());

    // One of two is refused by the engine.
    let q = f.invoke(c, "volumes-unused", &node("volumes"), &[("named", "true")]);
    f.says(
        "volume-rm.err",
        "Error response from daemon: data is busy\n",
    );
    f.says("volume-rm.code", "1");
    f.says("volume-rm+volume-inspect.out", &format!("[{again}]"));
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended(c);
    assert!(
        matches!(&end, OperationState::Failed(m) if m.contains("1 are gone, 1 stay") && m.contains("data is busy")),
        "{end:?}"
    );
    let rm = f.ran("rm");
    assert_eq!(rm.len(), 1);
    assert_eq!(rm[0][rm[0].len() - 3..], ["--", "0a1b", "data"]);
    assert!(f.ran("prune").is_empty());
    assert!(!rm[0].iter().any(|a| a == "--force"));
}

#[test]
fn a_volume_is_made_once_and_a_foreign_driver_is_asked_about() {
    let mut f = fixture();
    let (_engine, c) = f.with_stores();
    let why = f.refused(c, "volume-create", "volumes", &[("name", "data")]);
    assert!(why.contains("a volume data already"), "{why}");
    for bad in ["--opt=device=/etc", "../x", "a b"] {
        let why = f.refused(c, "volume-create", "volumes", &[("name", bad)]);
        assert!(why.contains("not a name"), "{why}");
    }
    f.says("volume-inspect.out", "[]");
    let input = [
        ("name", "fresh"),
        ("driver", "vendor/nfs"),
        ("labels", "team=a\n"),
    ];
    let q = f.invoke(c, "volume-create", &node("volumes"), &input);
    assert!(
        q.elevated
            .as_deref()
            .unwrap_or_default()
            .contains("vendor/nfs")
    );
    assert!(q.classes.contains(&ServiceClass::Execute));
    f.ide.service_decline();

    let q = f.invoke(c, "volume-create", &node("volumes"), &[input[0], input[2]]);
    assert_eq!(q.changes, ["Volume fresh: created, empty"]);
    assert_eq!(q.elevated, None);
    f.says(
        "volume-create+volume-inspect.out",
        r#"[{"Name":"fresh","Driver":"local"}]"#,
    );
    f.ide.service_confirm(q.id).unwrap();
    assert_eq!(
        f.ended(c),
        OperationState::Completed("fresh is there".into())
    );
    let made = f.ran("create").remove(0);
    let at = made.iter().position(|a| a == "create").unwrap();
    assert_eq!(
        made[at + 1..],
        ["--driver=local", "--label=team=a", "--", "fresh"]
    );
}

#[test]
fn a_container_joins_and_leaves_a_network_and_the_person_reads_who_it_meets() {
    let mut f = fixture();
    let (_engine, c) = f.with_stores();
    f.api_uses_them(true);
    let shop = node("n:f1");
    let why = f.refused(c, "network-connect", "n:f1", &[("container", "api")]);
    assert!(why.contains("in the network shop already"), "{why}");

    let q = f.invoke(c, "network-disconnect", &shop, &[("container", "api")]);
    assert_eq!(q.changes, ["api leaves shop"]);
    let calm = std::fs::read_to_string(f.bin.join("container-inspect.out")).unwrap();
    f.api_uses_them(false);
    let without = std::fs::read_to_string(f.bin.join("container-inspect.out")).unwrap();
    f.says("container-inspect.out", &calm);
    f.says("network-disconnect+container-inspect.out", &without);
    f.ide.service_confirm(q.id).unwrap();
    assert_eq!(f.ended(c), OperationState::Completed("Disconnected".into()));

    let input = [("container", "api"), ("alias", "backend")];
    let q = f.invoke(c, "network-connect", &shop, &input);
    assert_eq!(
        q.changes,
        [
            "api joins shop. No other container is in it",
            "api can reach other computers through it"
        ]
    );
    f.says("network-connect.hold", "");
    let op = f.ide.service_confirm(q.id).unwrap();
    f.wait("the call", |_| true);
    let start = std::time::Instant::now();
    while f.ran("connect").is_empty() {
        assert!(start.elapsed() < std::time::Duration::from_secs(20));
        f.wait("a turn", |_| true);
    }
    f.ide.service_cancel_operation(op);
    let end = f.ended(c);
    assert!(matches!(end, OperationState::Uncertain(_)), "{end:?}");
    let ran = f.ran("connect");
    assert_eq!(ran.len(), 1, "never tried again");
    assert_eq!(
        ran[0][ran[0].len() - 4..],
        ["--alias=backend", "--", "f1", "a1"]
    );
}

#[test]
fn a_network_is_made_as_it_was_described() {
    let mut f = fixture();
    let (_engine, c) = f.with_stores();
    let why = f.refused(c, "network-create", "networks", &[("name", "shop")]);
    assert!(why.contains("a network shop already"), "{why}");
    let bad = [("name", "inner"), ("subnet", "10.0.0.0/8 --opt x")];
    let why = f.refused(c, "network-create", "networks", &bad);
    assert!(why.contains("no range of addresses"), "{why}");
    let input = [
        ("name", "inner"),
        ("internal", "true"),
        ("subnet", "10.9.0.0/24"),
    ];
    let q = f.invoke(c, "network-create", &node("networks"), &input);
    assert_eq!(q.changes[1], "Containers in it reach only each other");
    f.says(
        "network-create+network-inspect.out",
        &format!("[{}]", net("f9", "inner", "bridge", true)),
    );
    f.ide.service_confirm(q.id).unwrap();
    assert_eq!(
        f.ended(c),
        OperationState::Completed("inner is there".into())
    );
    let made = f.ran("create").remove(0);
    let at = made.iter().position(|a| a == "create").unwrap();
    assert_eq!(
        made[at + 1..],
        [
            "--driver=bridge",
            "--subnet=10.9.0.0/24",
            "--internal",
            "--",
            "inner"
        ]
    );
}

/// A question names all that goes, so not everything goes at once.
#[test]
fn unused_images_go_in_parts_that_a_question_can_name() {
    let mut f = fixture();
    let (_engine, c, _) = f.with_images();
    let mut list = String::new();
    for i in 0..34 {
        let id = format!("sha256:{i:020x}");
        let (used, tag) = (u8::from(i == 0), if i == 1 { "1" } else { "<none>" });
        list += &format!(
            "{{\"id\":\"{id}\",\"repository\":\"{}\",\"tag\":\"{tag}\",\"containers\":\"{used}\"}}\n",
            if i == 1 { "shop" } else { "<none>" }
        );
        f.has_image(&id, if i == 1 { &["shop:1"] } else { &[] });
    }
    f.says("image.out", &list);
    let q = f.invoke(c, "images-unused", &node("images"), &[]);
    assert_eq!(q.changes.len(), 31, "{q:?}");
    assert_eq!(q.changes[30], "2 more that nothing uses stay for now");
    assert!(!q.changes.iter().any(|l| l.contains("shop:1")), "{q:?}");
    f.ide.service_confirm(q.id).unwrap();
    let end = f.ended(c);
    assert_eq!(end, OperationState::Completed("Removed 30".into()));
    let rm = f.ran("rm").remove(0);
    let at = rm.iter().position(|a| a == "--").unwrap();
    assert_eq!(rm.len() - at - 1, 30);
    let left: String = list.lines().filter(|l| l.contains("shop")).collect();
    f.says("image.out", &left);
    let q = f.invoke(c, "images-unused", &node("images"), &[("named", "true")]);
    assert!(q.changes.iter().any(|l| l.contains("shop:1")), "{q:?}");
}

// ---- DS-015: run configurations --------------------------------------------

use ide_core::run_sessions::{ComponentState, PreviewComponent, RunMode};

impl Fixture {
    /// Make this the configuration `it` of the workspace, whose folder is
    /// trusted.
    fn configures(&mut self, run: &str, settings: &[(&str, &str)]) {
        // Compose has its variables from its files.
        let env = if run == "compose" {
            ""
        } else {
            "env = [{ name = \"TOKEN\", value = \"plum\" }]\n"
        };
        let root = self.base.join("work");
        std::fs::create_dir_all(root.join(".sorite")).unwrap();
        let settings: Vec<String> = settings
            .iter()
            .map(|(k, v)| format!("{k} = {v:?}"))
            .collect();
        let text = format!(
            "version = 1\n[[configuration]]\nid = \"it\"\nname = \"It\"\ntype = \"service\"\n{env}\
             [configuration.service]\nservice = \"{KIND}\"\nrun = \"{run}\"\nsettings = {{ {} }}\n",
            settings.join(", ")
        );
        std::fs::write(root.join(".sorite/run.toml"), text).unwrap();
        self.ide.open_workspace(&root).unwrap();
        self.ide.set_workspace_trust(true).unwrap();
        for e in self.ide.run_configurations() {
            assert!(e.runnable(), "{:?}", e.issues);
        }
    }

    /// What it would do, or why it cannot.
    fn previews(&mut self) -> Result<PreviewComponent, String> {
        let mut seen = None;
        self.wait("the preview", |ide| {
            ide.prepare_run_preview("it");
            let preview = ide.run_configuration_preview("it", RunMode::Run).unwrap();
            let c = preview.components[0].clone();
            let why = c
                .notes
                .iter()
                .find(|n| !n.contains("is asked for the command"));
            seen = match (why, c.args.is_empty()) {
                (Some(why), _) => Some(Err(why.clone())),
                (None, false) => Some(Ok(c)),
                (None, true) => None,
            };
            seen.is_some()
        });
        seen.unwrap()
    }

    /// Agree to it, start it, and return its session.
    fn starts(&mut self) -> ide_core::run_sessions::RunSessionId {
        if let Some(terms) = self.previews().unwrap().agree {
            self.ide.agree_to_service_run("it", &terms).unwrap();
        }
        self.ide
            .start_run_configuration("it", RunMode::Run)
            .unwrap()
    }

    /// How it ended, once nothing of it goes on.
    fn finished(
        &mut self,
        c: ServiceConnectionId,
        session: &ide_core::run_sessions::RunSessionId,
    ) -> ComponentState {
        self.wait("the end", |ide| {
            ide.run_session(session).unwrap().is_finished()
                && ide.service_operations(c).iter().all(|o| !o.state.is_live())
        });
        let session = self.ide.run_session(session).unwrap();
        session.components[0].state.clone()
    }
}

/// Each setting becomes exactly one argument, whatever is in it, and what
/// gives a container more than others is said before it starts.
#[test]
fn a_run_of_a_container_is_what_its_configuration_says() {
    let mut f = fixture();
    let (_engine, _, _) = f.with_images();
    let root = f.base.join("work");
    std::fs::create_dir_all(root.join(".web")).unwrap();
    let image = format!("{HOST}/ana/shop:1");
    f.configures(
        "container",
        &[
            ("image", &image),
            ("command", "sh\n-c\n--privileged; echo 'a b'"),
            ("folder", "change"),
            ("inside", "/shop"),
            ("mounts", "data:/data:ro\n./.web:/srv:ro"),
            ("ports", "8080:80\n0.0.0.0:53:53/udp\n9000"),
            ("network", "host"),
            ("workdir", "/srv"),
            ("user", "1000:1000"),
        ],
    );
    let it = f.previews().unwrap();
    let run = it.args.iter().position(|a| a == "run").unwrap();
    let here = |p: &Path| p.display().to_string();
    assert_eq!(
        it.args[run + 1..],
        [
            "--rm",
            "--pull=never",
            "--label=dev.sorite.run=sorite-run",
            &format!("--mount=type=bind,source={},target=/shop", here(&root)),
            "--mount=type=volume,source=data,target=/data,readonly",
            &format!(
                "--mount=type=bind,source={},target=/srv,readonly",
                here(&root.join(".web"))
            ),
            "--publish=127.0.0.1:8080:80/tcp",
            "--publish=0.0.0.0:53:53/udp",
            "--publish=127.0.0.1::9000/tcp",
            "--network=host",
            "--workdir=/srv",
            "--user=1000:1000",
            "--env=TOKEN",
            "--",
            &image,
            "sh",
            "-c",
            "--privileged; echo 'a b'",
        ]
    );
    // Always in full in what it does. The question says it too, or, when
    // the paths are too long for one sentence, that there is more to read.
    let does = it.does.join("\n");
    for more in ["answers other computers at 0.0.0.0, 53", "can change "] {
        assert!(does.contains(more), "{does}");
    }
    let terms = it.agree.unwrap().words;
    let told = terms.contains("can change ") || terms.ends_with("as said above");
    assert!(told, "{terms}");
    assert!(!format!("{:?}{:?}", it.args, it.does).contains("plum"));
}

/// What would be read as something else, or leads out of the folder, is
/// refused with a reason, and nothing is started.
#[test]
fn a_run_that_is_not_what_it_seems_is_refused() {
    let mut f = fixture();
    f.with_images();
    let root = f.base.join("work");
    std::fs::create_dir_all(&root).unwrap();
    let image = format!("{HOST}/ana/shop:1");
    let mut cases = vec![
        ("mounts", "../secrets:/x"),
        ("mounts", "./../secrets:/x"),
        ("mounts", "./missing:/x"),
        ("mounts", "-v:/x"),
        ("mounts", "data"),
        ("mounts", "data:/x,volume-driver=evil"),
        ("mounts", "data:/x/../../y"),
        ("ports", "80:80:80:80"),
        ("ports", "99999:80"),
        ("ports", "example.com:80:80"),
        ("network", "container:other"),
        ("network", "--privileged"),
        ("workdir", "srv"),
        ("inside", "/"),
        ("user", "-u"),
        ("user", "a b"),
        ("image", "--privileged"),
        ("image", "a b"),
    ];
    std::fs::create_dir(f.base.join("secrets")).unwrap();
    if cfg!(unix) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(f.base.join("secrets"), root.join("link")).unwrap();
        cases.push(("mounts", "./link:/x"));
    }
    for (key, value) in cases {
        let mut settings = vec![("folder", "read"), (key, value)];
        if key != "image" {
            settings.push(("image", &image));
        }
        f.configures("container", &settings);
        let why = f.previews().map(|p| p.args).expect_err(value);
        assert!(!why.is_empty(), "{value}");
        println!("{key} = {value}: {why}");
    }
    assert!(f.did("run").is_empty());
}

/// A download comes first. When it is stopped nobody knows how far it
/// came: nothing is started, and it is not repeated.
#[test]
fn a_run_whose_download_was_interrupted_starts_nothing() {
    let mut f = fixture();
    let (_engine, c, _) = f.with_images();
    let image = format!("{HOST}/ana/tool:1");
    f.configures("container", &[("image", &image)]);
    f.says("image-pull.hold", "");
    let it = f.previews().unwrap();
    let from = format!("Image {image}: downloaded from {HOST}");
    assert!(it.does.contains(&from), "{:?}", it.does);
    assert!(f.ran("pull").is_empty(), "a preview downloads nothing");
    let session = f.starts();
    let bin = f.bin.clone();
    f.wait("the download", |_| bin.join("signed").exists());
    f.ide.stop_run_session(&session).unwrap();
    f.finished(c, &session);
    let all = f.ide.service_operations(c);
    let uncertain =
        |o: &ide_core::services::OperationView| matches!(o.state, OperationState::Uncertain(_));
    assert!(all.iter().any(uncertain), "{all:?}");
    assert_eq!(f.ran("pull").len(), 1);
    assert!(f.did("run").is_empty());

    // One that fails says why, and starts nothing either.
    std::fs::remove_file(f.bin.join("image-pull.hold")).unwrap();
    f.says("image-pull.code", "1");
    f.says("image-pull.err", "manifest unknown\n");
    let session = f.starts();
    let end = f.finished(c, &session);
    assert!(
        matches!(&end, ComponentState::Failed(why) if why.contains("manifest unknown")),
        "{end:?}"
    );
    assert!(f.did("run").is_empty());

    // And one that came is run once, with the variable only named.
    std::fs::remove_file(f.bin.join("image-pull.code")).unwrap();
    std::fs::remove_file(f.bin.join("image-pull.err")).unwrap();
    let there = f
        .bin
        .join("have")
        .join(format!("{HOST}/ana/shop:1").replace(['/', ':'], "_"));
    std::fs::copy(there, f.bin.join("pulled")).unwrap();
    let session = f.starts();
    let end = f.finished(c, &session);
    assert!(!matches!(end, ComponentState::Failed(_)), "{end:?}");
    let ran = f.did("run");
    assert_eq!(ran.len(), 1);
    assert!(ran[0].contains(&"--env=TOKEN".to_owned()), "{ran:?}");
    assert!(!format!("{:?}", f.calls()).contains("plum"));
}

/// A run never replaces what is there: that is for the person to do.
#[test]
fn a_run_that_would_replace_a_container_is_refused() {
    let mut f = fixture();
    let (_engine, _, _) = f.with_project(&container("a1", "shop-web-1", "running", "shop"));
    for (web, services, sound) in [("Recreated", "web", false), ("Running", "web, db", true)] {
        f.says("compose-try-up.out", &tried(web));
        f.configures(
            "compose",
            &[("file", "compose.yaml"), ("services", services)],
        );
        let seen = f.previews();
        assert_eq!(seen.is_ok(), sound, "{seen:?}");
        if let Err(why) = seen {
            assert!(why.contains("shop-web-1"), "{why}");
        }
    }
    let up = f.composed("up");
    assert!(up.iter().all(|c| c.contains(&"--dry-run".to_owned())));
}
