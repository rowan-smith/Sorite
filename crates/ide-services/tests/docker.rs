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
        assert_eq!(
            rest,
            ["--host", &engine.address, "version", "--format", "json"]
        );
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
