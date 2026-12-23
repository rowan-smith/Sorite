//! Hosted Git services (Phase 3 037) end to end against a local API
//! fixture: a loopback server that answers with hand-written GitLab API
//! fixtures and records what it received. No real service, account or
//! token is used; tokens here are synthetic and live in an in-memory
//! credential store.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::credentials::{CredentialChoice, MemoryStore};
use ide_core::hosting::{HostingActionState, HostingDetection, HostingFetchState};
use ide_core::{Ide, IdeOptions};
use ide_hosting::{
    Action, ActionKind, Answer, ApiRequest, ApiResponse, ChangeState, HostedRepo, HostingError,
    HostingProvider, Instance, Query, QueryKind, Registration, ReviewVerdict, StateFilter,
};

const TOKEN: &str = "glpat-synthetic-0123456789";

/// One request as the fixture received it.
#[derive(Debug, Clone)]
struct Seen {
    method: String,
    target: String,
    /// Header lines, lower case.
    head: String,
    body: String,
}

/// A canned answer: status, extra headers, body.
type Route = (u16, Vec<(String, String)>, Vec<u8>);

struct Server {
    web: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    routes: Arc<Mutex<BTreeMap<String, Route>>>,
}

fn gitlab_fixture(name: &str) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../extensions/version-control/gitlab/tests/fixtures");
    fs::read(dir.join(name)).unwrap()
}

fn serve() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let web = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let routes: Arc<Mutex<BTreeMap<String, Route>>> = Arc::new(Mutex::new(BTreeMap::new()));
    let (s, r) = (Arc::clone(&seen), Arc::clone(&routes));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let (s, r) = (Arc::clone(&s), Arc::clone(&r));
            thread::spawn(move || {
                let mut data = Vec::new();
                let mut buf = [0u8; 4096];
                let (head, body) = loop {
                    if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&data[..end]).into_owned();
                        let length: usize = head
                            .to_ascii_lowercase()
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse().ok())
                            .unwrap_or(0);
                        if data.len() >= end + 4 + length {
                            let body = String::from_utf8_lossy(&data[end + 4..end + 4 + length])
                                .into_owned();
                            break (head, body);
                        }
                    }
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => data.extend_from_slice(&buf[..n]),
                    }
                };
                let mut first = head.lines().next().unwrap_or("").split(' ');
                let method = first.next().unwrap_or("").to_owned();
                let target = first.next().unwrap_or("").to_owned();
                s.lock().unwrap().push(Seen {
                    method: method.clone(),
                    target: target.clone(),
                    head: head.to_ascii_lowercase(),
                    body,
                });
                let key = format!("{method} {target}");
                let route = r.lock().unwrap().get(&key).cloned();
                let (status, headers, body) = match route {
                    Some((0, _, _)) => {
                        // Stall: never answer.
                        thread::sleep(Duration::from_secs(30));
                        return;
                    }
                    Some(route) => route,
                    None => (404, Vec::new(), b"{\"message\":\"404 Not Found\"}".to_vec()),
                };
                let mut response = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                );
                for (k, v) in headers {
                    response.push_str(&format!("{k}: {v}\r\n"));
                }
                response.push_str("\r\n");
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.shutdown(std::net::Shutdown::Write);
            });
        }
    });
    Server { web, seen, routes }
}

impl Server {
    fn route(
        &self,
        method: &str,
        target: &str,
        status: u16,
        headers: &[(&str, &str)],
        body: Vec<u8>,
    ) {
        self.routes.lock().unwrap().insert(
            format!("{method} {target}"),
            (
                status,
                headers
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
                body,
            ),
        );
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", dir)
        .output()
        .expect("these tests need git on PATH");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
    ide: Ide,
    server: Server,
}

const LIST: &str = "/api/v4/projects/group%2Fproj/merge_requests?state=opened&order_by=updated_at&sort=desc&per_page=50&page=1";

fn fixture(extra_settings: &str) -> Fixture {
    let server = serve();
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("app");
    fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q"]);
    fs::write(root.join("a.txt"), "one\n").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "init"]);
    // Credentials in a remote address are never kept or shown.
    let origin = server.web.replace("http://", "http://someone:hunter2@") + "/group/proj.git";
    git(&root, &["remote", "add", "origin", &origin]);
    git(
        &root,
        &[
            "remote",
            "add",
            "mirror",
            "git@github.com:octo-org/hello.git",
        ],
    );
    git(
        &root,
        &["remote", "add", "elsewhere", "https://example.com/a/b.git"],
    );
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        format!(
            "[hosting]\n{extra_settings}\n[[hosting.instance]]\nprovider = \"gitlab\"\nurl = \"{}\"\n",
            server.web
        ),
    )
    .unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(&config));
    options.credentials = CredentialChoice::Store(Arc::new(MemoryStore::default()));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    server.route(
        "GET",
        LIST,
        200,
        &[("X-Next-Page", "")],
        gitlab_fixture("merge_requests.json"),
    );
    Fixture {
        _dir: dir,
        root,
        config,
        ide,
        server,
    }
}

impl Fixture {
    fn settle(&mut self, what: &str, mut done: impl FnMut(&Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
            if done(&self.ide) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn detect(&mut self) -> HostedRepo {
        self.ide.vcs_activate();
        self.settle("the repository", |ide| {
            !ide.vcs_discovering() && !ide.vcs_repositories().is_empty()
        });
        self.ide.hosting_detect().unwrap();
        self.settle("hosted repositories", |ide| {
            ide.hosting_detection() == HostingDetection::Done
        });
        let local = self
            .ide
            .hosting_repositories()
            .into_iter()
            .find(|r| r.remote == "origin")
            .expect("origin is hosted on the configured instance");
        local.hosted
    }

    fn credentials_loaded(&mut self) {
        self.ide.open_credentials();
        self.settle("the credential store", |ide| ide.credential_status().loaded);
    }

    fn read(&mut self, repo: &HostedRepo, query: Query) -> HostingFetchState {
        let id = self.ide.hosting_fetch(repo, query).unwrap();
        self.settle("the read", |ide| {
            ide.hosting_fetch_state(id) != Some(HostingFetchState::Loading)
        });
        self.ide.hosting_fetch_state(id).unwrap()
    }
}

#[test]
fn remotes_are_matched_locally_and_nothing_is_sent_until_asked() {
    let mut f = fixture("");
    let repo = f.detect();
    let repos = f.ide.hosting_repositories();
    // origin (configured instance) and mirror (github.com); not example.com.
    let mut remotes: Vec<_> = repos.iter().map(|r| r.remote.as_str()).collect();
    remotes.sort();
    assert_eq!(remotes, ["mirror", "origin"]);
    let origin = repos.iter().find(|r| r.remote == "origin").unwrap();
    assert_eq!(origin.repository, f.root);
    assert_eq!(origin.noun, "merge request");
    assert!(!origin.address.contains("hunter2"), "{}", origin.address);
    assert!(!format!("{repos:?}").contains("hunter2"));
    assert_eq!(repo.path, "group/proj");
    assert_eq!(repo.instance.api, format!("{}/api/v4", f.server.web));
    let github = repos.iter().find(|r| r.remote == "mirror").unwrap();
    assert_eq!(github.hosted.instance.api, "https://api.github.com");
    assert_eq!(github.noun, "pull request");
    // Finding them sent nothing to any service.
    assert!(f.server.seen().is_empty());
}

#[test]
fn reads_are_anonymous_until_signed_in_and_the_token_is_never_shown() {
    let mut f = fixture("");
    let repo = f.detect();
    f.credentials_loaded();
    let state = f.read(
        &repo,
        Query::ChangeRequests {
            state: StateFilter::Open,
            page: 1,
        },
    );
    let HostingFetchState::Ready(answer) = state else {
        panic!("{state:?}")
    };
    let Answer::ChangeRequests(page) = answer.as_ref() else {
        panic!()
    };
    assert_eq!(page.items[0].number, 7);
    assert_eq!(page.items[0].state, ChangeState::Open);
    let first = f.server.seen().pop().unwrap();
    assert_eq!(first.method, "GET");
    assert_eq!(first.target, LIST);
    assert!(!first.head.contains("authorization"), "{}", first.head);

    let web = repo.instance.web.clone();
    f.ide.set_hosting_token(&web, Some(TOKEN.into())).unwrap();
    assert!(f.ide.hosting_repositories().iter().any(|r| r.signed_in));
    f.read(
        &repo,
        Query::ChangeRequests {
            state: StateFilter::Open,
            page: 1,
        },
    );
    let second = f.server.seen().pop().unwrap();
    assert!(
        second.head.contains(&format!(
            "authorization: bearer {}",
            TOKEN.to_ascii_lowercase()
        )),
        "{}",
        second.head
    );

    // A failing read never shows the token, even when the service echoes it.
    let echo = "/api/v4/projects/group%2Fproj/merge_requests/9";
    f.server.route(
        "GET",
        echo,
        403,
        &[],
        format!("{{\"message\":\"token {TOKEN} lacks scope\"}}").into_bytes(),
    );
    let state = f.read(&repo, Query::ChangeRequest { number: 9 });
    let HostingFetchState::Failed(why) = &state else {
        panic!("{state:?}")
    };
    assert!(why.contains("refused by the service"), "{why}");
    // The service's message is kept, the token in it masked.
    assert!(why.contains("lacks scope"), "{why}");
    for (what, text) in [
        ("fetches", format!("{:?}", f.ide.hosting_fetches())),
        (
            "repositories",
            format!("{:?}", f.ide.hosting_repositories()),
        ),
        ("log", format!("{:?}", ide_process::outbound::log())),
        ("status", format!("{:?}", f.ide.credential_status())),
    ] {
        assert!(!text.contains(TOKEN), "{what}: {text}");
    }
    // Nothing is written to the settings or any other file in config.
    for entry in fs::read_dir(&f.config).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            assert!(
                !fs::read_to_string(&path)
                    .unwrap_or_default()
                    .contains(TOKEN),
                "{path:?}"
            );
        }
    }

    // Signing out removes it; the next read is anonymous again.
    f.ide.set_hosting_token(&web, None).unwrap();
    f.read(
        &repo,
        Query::ChangeRequests {
            state: StateFilter::Open,
            page: 1,
        },
    );
    assert!(
        !f.server
            .seen()
            .pop()
            .unwrap()
            .head
            .contains("authorization")
    );
}

#[test]
fn files_comments_and_checks_are_read_and_bounded() {
    let mut f = fixture("");
    let repo = f.detect();
    f.credentials_loaded();
    let p = "/api/v4/projects/group%2Fproj";
    f.server.route(
        "GET",
        &format!("{p}/merge_requests/7/diffs?per_page=50&page=1"),
        200,
        &[],
        gitlab_fixture("diffs.json"),
    );
    f.server.route(
        "GET",
        &format!("{p}/merge_requests/7/discussions?per_page=50&page=1"),
        200,
        &[("X-Next-Page", "2")],
        gitlab_fixture("discussions.json"),
    );
    f.server.route(
        "GET",
        &format!("{p}/repository/commits/4444444444444444444444444444444444444444/statuses?per_page=50&page=1"),
        200,
        &[],
        gitlab_fixture("statuses.json"),
    );
    let HostingFetchState::Ready(files) = f.read(&repo, Query::Files { number: 7, page: 1 }) else {
        panic!()
    };
    let Answer::Files(files) = files.as_ref() else {
        panic!()
    };
    assert_eq!(files.items.len(), 3);
    let HostingFetchState::Ready(notes) = f.read(&repo, Query::Comments { number: 7, page: 1 })
    else {
        panic!()
    };
    let Answer::Comments(notes) = notes.as_ref() else {
        panic!()
    };
    assert_eq!(notes.next, Some(2));
    let HostingFetchState::Ready(checks) = f.read(
        &repo,
        Query::Checks {
            commit: "4444444444444444444444444444444444444444".into(),
            page: 1,
        },
    ) else {
        panic!()
    };
    let Answer::Checks(checks) = checks.as_ref() else {
        panic!()
    };
    assert_eq!(checks.items.len(), 4);
    // Not offered by GitLab; refused before anything is sent.
    let before = f.server.seen().len();
    assert!(
        f.ide
            .hosting_fetch(&repo, Query::ReviewComments { number: 7, page: 1 })
            .is_err()
    );
    assert!(
        f.ide
            .hosting_fetch(
                &repo,
                Query::ChangeRequests {
                    state: StateFilter::Open,
                    page: 0
                }
            )
            .is_err()
    );
    assert_eq!(f.server.seen().len(), before);

    // An answer larger than Sorite reads is refused, not guessed at.
    let big = format!("{p}/merge_requests/8");
    f.server
        .route("GET", &big, 200, &[], vec![b' '; 5 * 1024 * 1024]);
    let state = f.read(&repo, Query::ChangeRequest { number: 8 });
    assert!(
        matches!(&state, HostingFetchState::Failed(w) if w.contains("larger")),
        "{state:?}"
    );

    // A redirect is shown, never followed.
    let moved = format!("{p}/merge_requests/10");
    f.server.route(
        "GET",
        &moved,
        302,
        &[("Location", "https://elsewhere.example/x")],
        Vec::new(),
    );
    let count = f.server.seen().len();
    let state = f.read(&repo, Query::ChangeRequest { number: 10 });
    assert!(
        matches!(&state, HostingFetchState::Failed(w) if w.contains("does not follow")),
        "{state:?}"
    );
    assert_eq!(f.server.seen().len(), count + 1);

    // A stalled read is cancelled at once.
    let stall = format!("{p}/merge_requests/11");
    f.server.route("GET", &stall, 0, &[], Vec::new());
    let id = f
        .ide
        .hosting_fetch(&repo, Query::ChangeRequest { number: 11 })
        .unwrap();
    let seen = Arc::clone(&f.server.seen);
    f.settle("the stalled request", |_| {
        seen.lock().unwrap().iter().any(|s| s.target == stall)
    });
    f.ide.cancel_hosting_fetch(id).unwrap();
    f.settle("the cancellation", |ide| {
        ide.hosting_fetch_state(id) == Some(HostingFetchState::Cancelled)
    });
}

#[test]
fn a_comment_is_sent_only_as_described_and_confirmed_once() {
    let mut f = fixture("");
    let repo = f.detect();
    f.credentials_loaded();
    let action = Action::Comment {
        number: 7,
        body: "Measured: 12% faster.".into(),
    };
    // Comments are sent as the person: signed out, nothing is described.
    let err = f
        .ide
        .hosting_prepare_action(&repo, action.clone())
        .unwrap_err();
    assert!(err.contains("sign in"), "{err}");
    f.ide
        .set_hosting_token(&repo.instance.web, Some(TOKEN.into()))
        .unwrap();
    let preview = f.ide.hosting_prepare_action(&repo, action).unwrap();
    assert_eq!(preview.method, "POST");
    assert_eq!(
        preview.url,
        format!(
            "{}/api/v4/projects/group%2Fproj/merge_requests/7/notes",
            f.server.web
        )
    );
    assert_eq!(preview.body, "{\"body\":\"Measured: 12% faster.\"}");
    assert!(
        preview.description.contains("merge request 7"),
        "{}",
        preview.description
    );
    assert!(!format!("{preview:?}").contains(TOKEN));
    // Describing sends nothing.
    assert!(f.server.seen().is_empty());

    // A changed preview is not what the person confirmed.
    let mut changed = preview.clone();
    changed.body = "{\"body\":\"something else\"}".into();
    assert!(f.ide.hosting_run_action(&changed).is_err());
    let mut elsewhere = preview.clone();
    elsewhere.url = "https://example.com/x".into();
    assert!(f.ide.hosting_run_action(&elsewhere).is_err());
    assert!(f.server.seen().is_empty());

    f.server.route(
        "POST",
        "/api/v4/projects/group%2Fproj/merge_requests/7/notes",
        201,
        &[],
        br#"{"id": 900, "body": "Measured: 12% faster."}"#.to_vec(),
    );
    let id = f.ide.hosting_run_action(&preview).unwrap();
    f.settle("the comment", |ide| {
        ide.hosting_actions()
            .iter()
            .any(|a| a.id == id && a.state != HostingActionState::Sending)
    });
    let sent = f.server.seen();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].method, "POST");
    assert_eq!(sent[0].body, preview.body);
    assert!(sent[0].head.contains("authorization: bearer"));
    let action = f.ide.hosting_actions().pop().unwrap();
    let HostingActionState::Done(outcome) = &action.state else {
        panic!("{action:?}")
    };
    assert_eq!(outcome.id.as_deref(), Some("900"));
    // The outcome is reported through the notification service, once.
    f.ide.poll(Instant::now());
    let sent: Vec<_> = f
        .ide
        .notifications_since(0)
        .changed
        .into_iter()
        .filter(|n| n.title == "Comment sent")
        .collect();
    assert_eq!(sent.len(), 1, "{sent:?}");
    // Used once.
    assert!(f.ide.hosting_run_action(&preview).is_err());
    assert_eq!(f.server.seen().len(), 1);
}

#[test]
fn turned_off_nothing_is_detected_or_read() {
    let mut f = fixture("enabled = false");
    let err = f.ide.hosting_detect().unwrap_err();
    assert!(err.contains("turned off"), "{err}");
    let repo = HostedRepo {
        instance: Instance::new("gitlab", &f.server.web, &format!("{}/api/v4", f.server.web)),
        path: "group/proj".into(),
    };
    assert!(
        f.ide
            .hosting_fetch(&repo, Query::ChangeRequest { number: 7 })
            .is_err()
    );
    assert!(f.server.seen().is_empty());
}

#[test]
fn only_known_instances_are_contacted_and_tokens_need_one() {
    let mut f = fixture("");
    f.credentials_loaded();
    // An instance the person did not configure is refused, whatever the
    // repository claims.
    let stranger = HostedRepo {
        instance: Instance::new("gitlab", "http://127.0.0.1:9", "http://127.0.0.1:9/api/v4"),
        path: "group/proj".into(),
    };
    let err = f
        .ide
        .hosting_fetch(&stranger, Query::ChangeRequest { number: 1 })
        .unwrap_err();
    assert!(err.contains("not a known or configured instance"), "{err}");
    assert!(
        f.ide
            .set_hosting_token("https://example.com", Some("x".into()))
            .is_err()
    );
    // A configured instance with a bad address is reported, not used.
    fs::write(
        f.config.join("settings.toml"),
        "[[hosting.instance]]\nprovider = \"gitlab\"\nurl = \"http://git.example.org\"\n\n[[hosting.instance]]\nprovider = \"bitbucket\"\nurl = \"https://b.example.org\"\n",
    )
    .unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(&f.config));
    options.credentials = CredentialChoice::Store(Arc::new(MemoryStore::default()));
    f.ide = Ide::new(options);
    let (instances, problems) = f.ide.hosting_instances();
    assert_eq!(
        instances.len(),
        2,
        "github.com and gitlab.com only: {instances:?}"
    );
    assert_eq!(problems.len(), 2, "{problems:?}");
}

/// A provider for a made-up service, to show the contract admits a second
/// registrant through the same registry and detection.
#[derive(Debug)]
struct Synthetic(ide_contracts::ContractVersion);

impl HostingProvider for Synthetic {
    fn id(&self) -> &str {
        "synthetic"
    }
    fn label(&self) -> &str {
        "Synthetic"
    }
    fn contract_version(&self) -> ide_contracts::ContractVersion {
        self.0
    }
    fn vcs_provider(&self) -> &str {
        "git"
    }
    fn change_request_noun(&self) -> &str {
        "change"
    }
    fn default_instances(&self) -> Vec<Instance> {
        vec![Instance::new(
            "synthetic",
            "https://synthetic.example",
            "https://synthetic.example/api",
        )]
    }
    fn api_base(&self, web: &str) -> String {
        format!("{web}/api")
    }
    fn valid_path(&self, path: &str) -> bool {
        path.split('/').count() == 2
    }
    fn supports(&self, _kind: QueryKind) -> bool {
        false
    }
    fn auth_header(&self, token: &str) -> (String, String) {
        ("authorization".into(), format!("Token {token}"))
    }
    fn request(&self, _: &HostedRepo, _: &Query) -> Result<ApiRequest, HostingError> {
        Err(HostingError::Unsupported("nothing".into()))
    }
    fn parse(&self, _: &HostedRepo, _: &Query, _: &ApiResponse) -> Result<Answer, HostingError> {
        Err(HostingError::Unsupported("nothing".into()))
    }
    fn action_request(&self, _: &HostedRepo, _: &Action) -> Result<ApiRequest, HostingError> {
        Err(HostingError::Unsupported("nothing".into()))
    }
    fn parse_action(
        &self,
        _: &HostedRepo,
        _: &Action,
        _: &ApiResponse,
    ) -> Result<ide_hosting::ActionOutcome, HostingError> {
        Err(HostingError::Unsupported("nothing".into()))
    }
}

#[test]
fn a_second_provider_registers_through_the_contract() {
    let mut f = fixture("");
    git(
        &f.root,
        &[
            "remote",
            "add",
            "synth",
            "https://synthetic.example/team/app.git",
        ],
    );
    let newer = ide_contracts::ContractVersion::new(
        ide_hosting::CONTRACT_VERSION.major,
        ide_hosting::CONTRACT_VERSION.minor + 1,
    );
    assert!(
        !f.ide
            .register_hosting_provider(Registration::built_in(Arc::new(Synthetic(newer))))
    );
    assert!(
        f.ide.hosting_refused()[0]
            .reason
            .contains("contract version")
    );
    assert!(
        f.ide
            .register_hosting_provider(Registration::built_in(Arc::new(Synthetic(
                ide_hosting::CONTRACT_VERSION
            ))))
    );
    assert!(
        !f.ide
            .register_hosting_provider(Registration::built_in(Arc::new(Synthetic(
                ide_hosting::CONTRACT_VERSION
            ))))
    );
    f.detect();
    let synth = f
        .ide
        .hosting_repositories()
        .into_iter()
        .find(|r| r.remote == "synth")
        .unwrap();
    assert_eq!(synth.provider_label, "Synthetic");
    assert_eq!(synth.hosted.path, "team/app");
    // It offers no reads: refused before anything is sent.
    assert!(
        f.ide
            .hosting_fetch(&synth.hosted, Query::ChangeRequest { number: 1 })
            .is_err()
    );
}

#[test]
fn a_changed_file_is_compared_locally_without_fetching() {
    let mut f = fixture("");
    let base = git(&f.root, &["rev-parse", "HEAD"]);
    fs::write(f.root.join("a.txt"), "one\ntwo\n").unwrap();
    git(&f.root, &["commit", "-q", "-am", "two"]);
    let head = git(&f.root, &["rev-parse", "HEAD"]);
    f.detect();
    let file = ide_hosting::ChangedFile {
        path: "a.txt".into(),
        previous_path: None,
        status: ide_hosting::FileStatus::Modified,
        additions: 1,
        deletions: 0,
        hunks: Vec::new(),
        patch: ide_hosting::PatchState::Missing,
    };
    let root = f.root.clone();
    let id = f
        .ide
        .hosting_compare_locally(&root, &base, &head, &file)
        .unwrap();
    f.settle("the comparison", |ide| {
        !matches!(
            ide.vcs_comparison(id),
            Some(ide_core::vcs::diff::ComparisonState::Loading)
        )
    });
    assert!(
        matches!(
            f.ide.vcs_comparison(id),
            Some(ide_core::vcs::diff::ComparisonState::Ready(_))
        ),
        "{:?}",
        f.ide.vcs_comparison(id)
    );
    let bad = ide_hosting::ChangedFile {
        path: "../outside".into(),
        ..file
    };
    assert!(
        f.ide
            .hosting_compare_locally(&root, &base, &head, &bad)
            .is_err()
    );
    assert!(f.server.seen().is_empty());
}

const HEAD: &str = "4444444444444444444444444444444444444444";
const MR: &str = "/api/v4/projects/group%2Fproj/merge_requests/7";

/// One merge request whose head is `head`, as GitLab answers it.
fn merge_request(head: &str) -> Vec<u8> {
    format!(
        r#"{{"iid": 7, "title": "Speed up", "author": {{"username": "alex"}}, "state": "opened",
        "source_branch": "faster", "target_branch": "main", "sha": "{head}",
        "diff_refs": {{"base_sha": "5555555555555555555555555555555555555555", "head_sha": "{head}",
        "start_sha": "6666666666666666666666666666666666666666"}},
        "updated_at": "2026-12-02T08:00:00.000Z", "web_url": "x", "description": "", "labels": []}}"#
    )
    .into_bytes()
}

impl Fixture {
    fn send(&mut self, preview: &ide_core::hosting::HostingActionPreview) -> HostingActionState {
        let id = self.ide.hosting_run_action(preview).unwrap();
        self.settle("the action", |ide| {
            ide.hosting_actions()
                .iter()
                .any(|a| a.id == id && a.state != HostingActionState::Sending)
        });
        self.ide
            .hosting_actions()
            .into_iter()
            .find(|a| a.id == id)
            .unwrap()
            .state
    }
}

/// ADR 0094 D2: a review preview is bound to the signed-in account and
/// the head it was described for; it works once, and a changed account
/// or head voids it before anything changes on the service.
#[test]
fn a_review_is_bound_to_the_account_and_head_it_was_described_for() {
    let mut f = fixture("");
    let repo = f.detect();
    f.credentials_loaded();
    let approve = Action::Review {
        number: 7,
        head: HEAD.into(),
        verdict: ReviewVerdict::Approve,
        body: String::new(),
    };
    // Sent as the person: signed out, nothing is described.
    let err = f
        .ide
        .hosting_prepare_action(&repo, approve.clone())
        .unwrap_err();
    assert!(err.contains("sign in"), "{err}");
    f.ide
        .set_hosting_token(&repo.instance.web, Some(TOKEN.into()))
        .unwrap();

    // A verdict GitLab has no request for is refused with its reason.
    let err = f
        .ide
        .hosting_prepare_action(
            &repo,
            Action::Review {
                number: 7,
                head: HEAD.into(),
                verdict: ReviewVerdict::RequestChanges,
                body: "Split it".into(),
            },
        )
        .unwrap_err();
    assert!(err.contains("GitLab offers no REST request"), "{err}");
    assert!(
        f.ide
            .hosting_offers(&repo, ActionKind::Review(ReviewVerdict::RequestChanges))
            .is_err()
    );
    assert!(
        f.ide
            .hosting_offers(&repo, ActionKind::ResolveThread)
            .is_ok()
    );

    // 1. Another account signed in after describing: refused, voided.
    let preview = f
        .ide
        .hosting_prepare_action(&repo, approve.clone())
        .unwrap();
    assert_eq!(preview.method, "POST");
    assert!(
        preview.url.ends_with("/merge_requests/7/approve"),
        "{}",
        preview.url
    );
    assert_eq!(preview.body, format!("{{\"sha\":\"{HEAD}\"}}"));
    assert!(
        preview
            .description
            .contains("Approve merge request 7 at 4444444"),
        "{}",
        preview.description
    );
    assert!(!format!("{preview:?}").contains(TOKEN));
    f.ide
        .set_hosting_token(&repo.instance.web, Some("glpat-someone-else-9876".into()))
        .unwrap();
    let err = f.ide.hosting_run_action(&preview).unwrap_err();
    assert!(err.contains("account changed"), "{err}");
    assert!(f.ide.hosting_run_action(&preview).is_err(), "voided");
    // Signing back in as the first account does not revive it.
    f.ide
        .set_hosting_token(&repo.instance.web, Some(TOKEN.into()))
        .unwrap();
    assert!(f.ide.hosting_run_action(&preview).is_err());
    assert!(f.server.seen().is_empty(), "nothing was read or sent");

    // 2. The head moved: the head is read again, the approval is not sent.
    f.server.route(
        "GET",
        MR,
        200,
        &[],
        merge_request("9999999999999999999999999999999999999999"),
    );
    let preview = f
        .ide
        .hosting_prepare_action(&repo, approve.clone())
        .unwrap();
    let state = f.send(&preview);
    let HostingActionState::Failed(why) = &state else {
        panic!("{state:?}")
    };
    assert!(why.contains("moved from 4444444 to 9999999"), "{why}");
    assert!(!why.contains(TOKEN));
    let seen = f.server.seen();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(
        (seen[0].method.as_str(), seen[0].target.as_str()),
        ("GET", MR)
    );
    assert!(f.ide.hosting_run_action(&preview).is_err(), "used once");

    // 3. The head is still the one described: read, then sent, once.
    f.server.route("GET", MR, 200, &[], merge_request(HEAD));
    f.server.route(
        "POST",
        &format!("{MR}/approve"),
        201,
        &[],
        br#"{"id": 7, "approved": true}"#.to_vec(),
    );
    let preview = f.ide.hosting_prepare_action(&repo, approve).unwrap();
    let state = f.send(&preview);
    assert!(matches!(state, HostingActionState::Done(_)), "{state:?}");
    let seen = f.server.seen();
    let last: Vec<_> = seen[1..]
        .iter()
        .map(|s| (s.method.as_str(), s.target.as_str()))
        .collect();
    let approve_path = format!("{MR}/approve");
    assert_eq!(last, [("GET", MR), ("POST", approve_path.as_str())]);
    assert_eq!(seen[2].body, preview.body);
    assert!(seen[2].head.contains("authorization: bearer"));
    assert!(f.ide.hosting_run_action(&preview).is_err(), "used once");
    f.ide.poll(Instant::now());
    let reported = f
        .ide
        .notifications_since(0)
        .changed
        .into_iter()
        .filter(|n| n.title == "Review sent")
        .count();
    assert_eq!(reported, 1);
}

/// ADR 0094 D2: a thread is resolved with a described PUT, bound to the
/// head like a review.
#[test]
fn a_thread_is_resolved_only_as_described() {
    let mut f = fixture("");
    let repo = f.detect();
    f.credentials_loaded();
    f.ide
        .set_hosting_token(&repo.instance.web, Some(TOKEN.into()))
        .unwrap();
    let thread = "6a9c1750b37d513a43987b574953fceb50b03ce7";
    let target = format!("{MR}/discussions/{thread}");
    f.server.route("GET", MR, 200, &[], merge_request(HEAD));
    f.server.route(
        "PUT",
        &target,
        200,
        &[],
        format!(r#"{{"id": "{thread}", "notes": []}}"#).into_bytes(),
    );
    let preview = f
        .ide
        .hosting_prepare_action(
            &repo,
            Action::ResolveThread {
                number: 7,
                head: HEAD.into(),
                thread: thread.into(),
                resolve: true,
            },
        )
        .unwrap();
    assert_eq!(preview.method, "PUT");
    assert_eq!(preview.body, "{\"resolved\":true}");
    // A changed method is not what the person confirmed.
    let mut changed = preview.clone();
    changed.method = "POST".into();
    assert!(f.ide.hosting_run_action(&changed).is_err());
    assert!(f.server.seen().is_empty());
    let state = f.send(&preview);
    assert!(matches!(state, HostingActionState::Done(_)), "{state:?}");
    let seen = f.server.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(
        (seen[1].method.as_str(), seen[1].target.as_str()),
        ("PUT", target.as_str())
    );
    assert_eq!(seen[1].body, "{\"resolved\":true}");
}

/// ADR 0094 D3: the provider-neutral filters give the same change
/// requests on both providers for the same states (one repository's
/// history written as each service's API would answer).
#[test]
fn filters_mean_the_same_on_both_providers() {
    use ide_hosting::{ApiResponse, Registry};
    let read = |p: &dyn HostingProvider, repo: &HostedRepo, state, file: &str| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../extensions/version-control/{file}"));
        let response = ApiResponse {
            status: 200,
            headers: Vec::new(),
            body: fs::read(dir).unwrap(),
            truncated: false,
        };
        let Answer::ChangeRequests(page) = p
            .parse(repo, &Query::ChangeRequests { state, page: 1 }, &response)
            .unwrap()
        else {
            panic!()
        };
        let mut numbers: Vec<u64> = page.items.iter().map(|c| c.number).collect();
        numbers.sort_unstable();
        numbers
    };
    let mut registry = Registry::default();
    registry.register(Registration::built_in(Arc::new(ide_hosting_github::GitHub)));
    registry.register(Registration::built_in(Arc::new(ide_hosting_gitlab::GitLab)));
    let github = registry
        .match_remote("https://github.com/octo-org/hello", &[])
        .unwrap();
    let gitlab = registry
        .match_remote("https://gitlab.com/group/sub/proj", &[])
        .unwrap();
    let (gh, gl) = (ide_hosting_github::GitHub, ide_hosting_gitlab::GitLab);
    for (state, gitlab_file) in [
        (
            StateFilter::Merged,
            "gitlab/tests/fixtures/merged_merge_requests.json",
        ),
        (
            StateFilter::ClosedUnmerged,
            "gitlab/tests/fixtures/closed_merge_requests.json",
        ),
    ] {
        let on_github = read(
            &gh,
            &github,
            state,
            "github/tests/fixtures/closed_pulls.json",
        );
        let on_gitlab = read(&gl, &gitlab, state, gitlab_file);
        assert_eq!(on_github, on_gitlab, "{state:?}");
        assert!(!on_github.is_empty());
    }
}
