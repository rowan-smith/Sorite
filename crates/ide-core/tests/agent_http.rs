//! AG-017: saved HTTP requests sent by an agent session. Each send is
//! bound by the person's approval to its destination, method, content and
//! credentials; a changed request is refused; a redirect ends the call;
//! only loopback destinations of a program the agent launched; credential
//! values never reach model-bound data or the audit.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ide_contracts::wire::CharterRequest;
use ide_core::access::{AgentBinding, CallContext, Caller, CancelToken, ContractError, Deadline};
use ide_core::agent_debug::{AgentBreakpointRequest, BreakpointAt};
use ide_core::agent_http::{AgentHttpStart, HttpApprovalState};
use ide_core::agent_sessions::RouteBinding;
use ide_core::config::ConfigPaths;
use ide_core::debug::SessionState;
use ide_core::http_client::HttpState;
use ide_core::languages::LanguageId;
use ide_core::languages::provider::{
    AdapterTransport, CancelToken as ProviderCancel, DebugConfig, DebugRequest, Invocation,
    LanguageProvider, LaunchPlan, ProjectDescriptor, ProjectTarget, ProviderError, ProviderId,
    ProviderRole, TargetKind, TaskDescriptor, TaskPlan, WorkspaceSnapshot,
};
use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
use ide_core::{Ide, IdeOptions, ProjectsState};

const SECRET: &str = "tok-5ecret-0123456789";

fn built(package: &str, bin: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("{bin}{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = std::process::Command::new(env!("CARGO"))
            .args(["build", "-p", package, "--bin", bin])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

/// How the fake debugger is started: extra arguments and the transport.
#[derive(Debug, Default)]
struct AdapterMode {
    args: Vec<String>,
    server: bool,
    /// `adapterID` (default `fake`) and version.
    adapter_id: Option<String>,
    version: Option<String>,
}

/// Language `apia`: one project marked by `apia.proj`, debugged by the
/// fake adapter, which "runs" the program text line by line.
#[derive(Debug)]
struct FakeLang {
    id: ProviderId,
    dap: PathBuf,
    mode: Arc<Mutex<AdapterMode>>,
}

impl LanguageProvider for FakeLang {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Project, ProviderRole::Debug]
    }
    fn discover_projects(
        &self,
        snapshot: &WorkspaceSnapshot,
        _: &ProviderCancel,
    ) -> Result<Vec<ProjectDescriptor>, ProviderError> {
        Ok(snapshot
            .files()
            .filter(|e| e.file_name() == "apia.proj")
            .map(|e| ProjectDescriptor {
                id: format!("{}#{}", self.id, e.folder()),
                provider: self.id.clone(),
                root: snapshot.absolute(e.folder()),
                language: LanguageId::new("apia"),
                model: Default::default(),
                toolchain: None,
                targets: vec![ProjectTarget {
                    name: "app".into(),
                    kind: TargetKind::Package,
                    package: None,
                    ..Default::default()
                }],
            })
            .collect())
    }
    fn tasks(&self, _: &ProjectDescriptor) -> Result<Vec<TaskDescriptor>, ProviderError> {
        Ok(Vec::new())
    }
    fn resolve_task(
        &self,
        _: &ProjectDescriptor,
        _: &TaskDescriptor,
    ) -> Result<TaskPlan, ProviderError> {
        Err(ProviderError::Unsupported {
            provider: self.id.clone(),
            role: "tasks",
        })
    }
    fn debug_plan(&self, config: &DebugConfig) -> Result<LaunchPlan, ProviderError> {
        let DebugRequest::Launch { program, args } = &config.request else {
            return Err(ProviderError::Unsupported {
                provider: self.id.clone(),
                role: "attach",
            });
        };
        let cwd = program.parent().unwrap().to_path_buf();
        let mode = self.mode.lock().unwrap();
        Ok(LaunchPlan {
            adapter: Invocation {
                program: self.dap.clone(),
                args: mode.args.clone(),
                cwd: cwd.clone(),
                env: BTreeMap::new(),
            },
            adapter_id: mode.adapter_id.clone().unwrap_or_else(|| "fake".into()),
            adapter_version: mode.version.clone(),
            request: config.request.clone(),
            arguments: serde_json::json!({ "program": program, "args": args, "cwd": cwd }),
            cwd,
            locals_without_side_effects: false,
            transport: if mode.server {
                AdapterTransport::Server
            } else {
                AdapterTransport::Stdio
            },
        })
    }
}

const MANIFEST: &str = "manifest_version = 2\nid = \"test.apia\"\nname = \"apia\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n\
     [[contributes.languages]]\nid = \"apia\"\nname = \"apia\"\nextensions = [\"apia\"]\n\
     providers = { project = \"test.apia/p\", debug = \"test.apia/p\" }\n";

/// What the fixture server saw: request lines and bodies.
struct Server {
    port: u16,
    hits: Arc<AtomicUsize>,
    seen: Arc<Mutex<Vec<String>>>,
}

fn serve(other_port: u16) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let (h, s) = (Arc::clone(&hits), Arc::clone(&seen));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (h, s) = (Arc::clone(&h), Arc::clone(&s));
            std::thread::spawn(move || {
                let mut stream = stream;
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                head.push_str(&line);
                let path = line.split_whitespace().nth(1).unwrap_or("").to_owned();
                let mut length = 0;
                loop {
                    let mut l = String::new();
                    if reader.read_line(&mut l).unwrap_or(0) == 0 || l == "\r\n" {
                        break;
                    }
                    if let Some(v) = l.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap_or(0);
                    }
                    head.push_str(&l);
                }
                let mut body = vec![0; length];
                let _ = reader.read_exact(&mut body);
                head.push_str(&String::from_utf8_lossy(&body));
                h.fetch_add(1, Ordering::SeqCst);
                s.lock().unwrap().push(head.clone());
                if path == "/slow" {
                    // Never answers: ends when the other side hangs up.
                    let _ = reader.read(&mut [0; 1]);
                    s.lock().unwrap().push("hung up".into());
                    return;
                }
                let (status, extra, reply) = match path.split('?').next().unwrap_or("") {
                    "/away" => (
                        "302 Found",
                        format!("Location: http://127.0.0.1:{other_port}/x\r\n"),
                        String::new(),
                    ),
                    "/same" => ("302 Found", "Location: /echo\r\n".to_owned(), String::new()),
                    _ => ("200 OK", String::new(), head),
                };
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{reply}",
                        reply.len()
                    )
                    .as_bytes(),
                );
            });
        }
    });
    Server { port, hits, seen }
}

const PROGRAM: &str = "a = 1\nb = 2\nc = 3\n";

fn http_file(port: u16) -> String {
    format!(
        "### Echo\nPOST {{{{base}}}}/echo?key={{{{token}}}}\nAuthorization: Bearer {{{{token}}}}\nContent-Type: text/plain\n\nhello {{{{token}}}}\n\n\
         ### Away\nGET {{{{base}}}}/away\n\n\
         ### Same\nGET {{{{base}}}}/same\n\n\
         ### Remote\nGET https://example.invalid/x\n\n\
         ### Other\nGET http://127.0.0.1:{port}/x\n\n\
         ### Slow\nGET {{{{base}}}}/slow\n"
    )
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    program: PathBuf,
    server: Server,
    other: Server,
    ide: Ide,
}

fn fixture() -> Fixture {
    ide_core::containment::use_test_supervisor();
    let other = serve(0);
    let server = serve(other.port);
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(root.join("api")).unwrap();
    fs::write(root.join("api/apia.proj"), "").unwrap();
    let program = root.join("api").join("script.apia");
    fs::write(&program, PROGRAM).unwrap();
    fs::write(root.join("api.http"), http_file(other.port)).unwrap();
    fs::write(
        root.join("http-client.env.json"),
        format!(
            r#"{{"local": {{"base": "http://127.0.0.1:{}"}}, "other": {{"base": "http://localhost:{}"}}}}"#,
            server.port, server.port
        ),
    )
    .unwrap();
    fs::write(
        root.join("http-client.private.env.json"),
        format!(r#"{{"local": {{"token": "{SECRET}"}}, "other": {{"token": "{SECRET}"}}}}"#),
    )
    .unwrap();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        "[ai]\nenabled = true\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\n",
    )
    .unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(&config));
    options.extra_extensions = vec![MANIFEST.to_owned()];
    options.providers = vec![Arc::new(FakeLang {
        id: ProviderId::parse("test.apia/p").unwrap(),
        dap: built("ide-debug", "ide-fake-dap"),
        mode: Arc::default(),
    }) as Arc<dyn LanguageProvider>];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.select_http_environment(Some("local"));
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let project = match ide.projects() {
        ProjectsState::Ready(report) => report.projects[0].id.clone(),
        _ => unreachable!(),
    };
    let mut c = RunConfiguration::new("script", "script", RunKind::Launch);
    c.project = Some(project);
    c.program = Some("api/script.apia".into());
    ide.save_run_configuration(c, Scope::Private, None).unwrap();
    Fixture {
        _dir: dir,
        root,
        program,
        server,
        other,
        ide,
    }
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
    }
}

const RUN: u64 = 7;

fn approve(f: &mut Fixture, classes: &[&str]) -> CallContext {
    let request = CharterRequest {
        roots: f
            .ide
            .roots()
            .iter()
            .map(|w| ide_contracts::wire::RootId(w.id().0))
            .collect(),
        configurations: vec!["script".into()],
        tests: Vec::new(),
        classes: classes.iter().map(|c| (*c).to_owned()).collect(),
        budgets: None,
        purpose: "check the endpoint".into(),
    };
    let route = RouteBinding {
        provider: "p".into(),
        model: "m".into(),
        endpoint: "http://127.0.0.1:9/v1".into(),
    };
    let draft = f.ide.agent_charter_draft(RUN, route, &request).unwrap();
    let session = f.ide.approve_agent_charter(draft).unwrap();
    CallContext::new(
        Caller::Agent {
            run: RUN,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    )
    .in_agent_session(AgentBinding {
        session,
        generation: f.ide.agent_session(session).unwrap().generation,
    })
    .with_route_endpoint("http://127.0.0.1:9/v1")
}

const CLASSES: &[&str] = &["debug.launch", "debug.breakpoints", "http.send"];

/// The agent's own launch, paused at its breakpoint (live).
fn launched(f: &mut Fixture, cx: &CallContext) -> u64 {
    f.ide
        .agent_set_breakpoint(
            cx,
            AgentBreakpointRequest {
                at: Some(BreakpointAt::Source {
                    path: f.program.clone(),
                    line: 2,
                }),
                ..Default::default()
            },
        )
        .unwrap();
    let id = f.ide.agent_debug_launch(cx, "script").unwrap();
    wait(&mut f.ide, "the agent's stop", |ide| {
        ide.debug_session_by_id(id)
            .is_some_and(|s| *s.state() == SessionState::Stopped)
    });
    id
}

fn reason<T: std::fmt::Debug>(result: Result<T, ContractError>) -> String {
    match result {
        Ok(ok) => panic!("allowed: {ok:?}"),
        Err(ContractError::Denied { reason, .. }) => reason,
        Err(other) => format!("{other:?}"),
    }
}

fn waiting(start: AgentHttpStart) -> u64 {
    match start {
        AgentHttpStart::Waiting { approval } => approval,
        other => panic!("{other:?}"),
    }
}

fn sent(start: AgentHttpStart) -> u64 {
    match start {
        AgentHttpStart::Sent { exchange } => exchange,
        other => panic!("{other:?}"),
    }
}

fn finished(
    f: &mut Fixture,
    cx: &CallContext,
    exchange: u64,
) -> ide_core::agent_http::AgentHttpResult {
    // Wait on the exchange's own state (no agent call, so no operation is
    // counted), then read the result once.
    let deadline = Instant::now() + Duration::from_secs(20);
    while f
        .ide
        .http_history()
        .iter()
        .any(|e| e.id.0 == exchange && e.state == ide_core::http_client::HttpState::Sending)
    {
        assert!(Instant::now() < deadline, "the request did not finish");
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(10));
    }
    let r = f.ide.agent_http_result(cx, exchange).unwrap();
    assert_ne!(r.state, "sending", "{r:?}");
    r
}

fn edit_file(f: &Fixture, from: &str, to: &str) {
    let path = f.root.join("api.http");
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains(from), "{from}");
    fs::write(&path, text.replacen(from, to, 1)).unwrap();
}

/// `wait` on the person's decision and on the answer (P4-034B): one
/// operation each, and waiting approves nothing.
#[test]
fn waiting_for_an_approval_and_a_result_is_one_operation_each() {
    let mut f = fixture();
    let cx = approve(&mut f, CLASSES);
    let session = cx.agent_session().unwrap().session;
    launched(&mut f, &cx);
    let approval = waiting(f.ide.agent_http_send(&cx, "api.http", "Echo").unwrap());
    let operations = |ide: &ide_core::Ide| ide.agent_session(session).unwrap().counters.operations;
    let before = operations(&f.ide);
    let ask = serde_json::json!({"approval": approval, "wait": true});
    let ticket = f
        .ide
        .call_capability(&cx, "sorite.http_approval", ask)
        .unwrap();
    for _ in 0..10 {
        f.ide.poll(Instant::now());
        assert!(f.ide.poll_capability(ticket).is_none(), "not decided");
    }
    assert_eq!(f.server.hits.load(Ordering::SeqCst), 0);
    assert!(f.ide.approve_agent_http(session, approval));
    let decided = f.ide.poll_capability(ticket).unwrap().unwrap().content;
    assert!(decided.to_lowercase().contains("approved"), "{decided}");
    assert_eq!(operations(&f.ide), before + 1);

    let exchange = sent(f.ide.agent_http_send(&cx, "api.http", "Echo").unwrap());
    let before = operations(&f.ide);
    let ask = serde_json::json!({"exchange": exchange, "wait": true});
    let ticket = f
        .ide
        .call_capability(&cx, "sorite.http_result", ask)
        .unwrap();
    let mut answer = None;
    let deadline = Instant::now() + Duration::from_secs(20);
    while answer.is_none() {
        assert!(Instant::now() < deadline, "the result never arrived");
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(5));
        answer = f.ide.poll_capability(ticket);
    }
    let result = answer.unwrap().unwrap().content;
    assert!(result.contains("\"status\":200"), "{result}");
    assert_eq!(operations(&f.ide), before + 1);
}

/// A request file in a personal folder is refused before it is read, so not
/// even the names of its requests are told.
#[test]
fn a_request_file_in_a_personal_folder_is_refused() {
    let mut f = fixture();
    let cx = approve(&mut f, CLASSES);
    launched(&mut f, &cx);
    let folder = f.root.join("kept");
    fs::create_dir_all(&folder).unwrap();
    fs::copy(f.root.join("api.http"), folder.join("api.http")).unwrap();
    waiting(f.ide.agent_http_send(&cx, "kept/api.http", "Echo").unwrap());
    f.ide.add_guidance_folder(&folder).unwrap();
    for request in ["Echo", "0", "no such request"] {
        let why = reason(f.ide.agent_http_send(&cx, "kept/api.http", request));
        assert!(why.contains("personal folder"), "{why}");
        assert!(!why.contains("Echo"), "{why}");
    }
    assert_eq!(f.server.hits.load(Ordering::SeqCst), 0);
}

#[test]
fn approval_binds_destination_method_content_and_credentials() {
    let mut f = fixture();
    let cx = approve(&mut f, CLASSES);
    let session = cx.agent_session().unwrap().session;
    launched(&mut f, &cx);
    // First: the person's approval, nothing sent.
    let first = waiting(f.ide.agent_http_send(&cx, "api.http", "Echo").unwrap());
    assert_eq!(
        waiting(f.ide.agent_http_send(&cx, "api.http", "0").unwrap()),
        first,
        "the same request waits on the same approval"
    );
    assert_eq!(f.server.hits.load(Ordering::SeqCst), 0);
    let view = f.ide.agent_session(session).unwrap().http[0].clone();
    assert_eq!(view.method, "POST");
    assert!(
        view.url
            .starts_with(&format!("http://127.0.0.1:{}/echo", f.server.port))
    );
    assert_eq!(view.environment.as_deref(), Some("local"));
    assert!(!format!("{view:?}").contains(SECRET));
    assert_eq!(
        f.ide.agent_http_approval_state(&cx, first).unwrap(),
        HttpApprovalState::Waiting
    );
    assert!(f.ide.approve_agent_http(session, first));
    let exchange = sent(f.ide.agent_http_send(&cx, "api.http", "Echo").unwrap());
    let result = finished(&mut f, &cx, exchange);
    assert_eq!(result.status, Some(200));
    assert_eq!(f.server.hits.load(Ordering::SeqCst), 1);
    // The server got the credential; the agent never sees it.
    assert!(f.server.seen.lock().unwrap()[0].contains(SECRET));
    let body = result.body.clone().unwrap();
    assert!(body.contains("POST /echo"), "{body}");
    let model_bound = serde_json::to_string(&result).unwrap();
    assert!(!model_bound.contains(SECRET), "{model_bound}");
    let evidence = result.evidence.unwrap();
    let (records, _) = f.ide.agent_evidence(session);
    let record = records.iter().find(|r| r.id == evidence).unwrap();
    assert!(
        format!("{record:?}").contains("\"http\"")
            || format!("{record:?}").contains("subsystem: \"http\"")
    );
    assert!(!format!("{records:?}").contains(SECRET));

    // A changed body, method, destination, credential or environment is
    // refused and asked for again; nothing more is sent.
    let changes: [(&str, &str); 4] = [
        ("hello {{token}}", "hello there {{token}}"),
        ("POST {{base}}/echo", "PUT {{base}}/echo"),
        ("/echo?key", "/echo2?key"),
        ("Bearer {{token}}", "Bearer {{token}}x"),
    ];
    for (from, to) in changes {
        // Approve what is current, then change it.
        // The approval that matches what is current (the first is still the
        // earlier one, which matches and sends again).
        let id = match f.ide.agent_http_send(&cx, "api.http", "Echo").unwrap() {
            AgentHttpStart::Waiting { approval } => {
                assert!(f.ide.approve_agent_http(session, approval));
                approval
            }
            AgentHttpStart::Sent { exchange } => {
                finished(&mut f, &cx, exchange);
                first
            }
        };
        edit_file(&f, from, to);
        let why = reason(f.ide.agent_http_send(&cx, "api.http", "Echo"));
        assert!(
            why.contains("changed since the person approved it"),
            "{from}: {why}"
        );
        assert_eq!(
            f.ide.agent_http_approval_state(&cx, id).unwrap(),
            HttpApprovalState::Superseded
        );
    }
    // The credential value itself (a new token in the private file).
    let id = waiting(f.ide.agent_http_send(&cx, "api.http", "Echo").unwrap());
    assert!(f.ide.approve_agent_http(session, id));
    let private = f.root.join("http-client.private.env.json");
    let text = fs::read_to_string(&private).unwrap();
    fs::write(&private, text.replacen(SECRET, "tok-other-0000000000", 1)).unwrap();
    let why = reason(f.ide.agent_http_send(&cx, "api.http", "Echo"));
    assert!(why.contains("changed since"), "{why}");
    // The environment the person selected.
    fs::write(&private, text).unwrap();
    let id = waiting(f.ide.agent_http_send(&cx, "api.http", "Echo").unwrap());
    assert!(f.ide.approve_agent_http(session, id));
    f.ide.select_http_environment(Some("other"));
    let why = reason(f.ide.agent_http_send(&cx, "api.http", "Echo"));
    assert!(why.contains("changed since"), "{why}");
    let hits = f.server.hits.load(Ordering::SeqCst);
    assert_eq!(hits, 2, "only the two matching sends reached the server");
    // A declined request is not sent.
    let id = waiting(f.ide.agent_http_send(&cx, "api.http", "Echo").unwrap());
    assert!(f.ide.decline_agent_http(session, id));
    assert!(matches!(
        f.ide.agent_http_send(&cx, "api.http", "Echo").unwrap(),
        AgentHttpStart::Waiting { .. }
    ));
    assert_eq!(f.server.hits.load(Ordering::SeqCst), hits);
    // No credential in the audit or the approvals.
    let view = f.ide.agent_session(session).unwrap();
    assert!(!format!("{:?}", view.audit).contains(SECRET));
    assert!(!format!("{:?}", view.http).contains(SECRET));
}

#[test]
fn a_redirect_ends_the_call() {
    let mut f = fixture();
    let cx = approve(&mut f, CLASSES);
    let session = cx.agent_session().unwrap().session;
    launched(&mut f, &cx);
    for name in ["Away", "Same"] {
        let id = waiting(f.ide.agent_http_send(&cx, "api.http", name).unwrap());
        assert!(f.ide.approve_agent_http(session, id));
        let exchange = sent(f.ide.agent_http_send(&cx, "api.http", name).unwrap());
        let result = finished(&mut f, &cx, exchange);
        assert_eq!(result.status, Some(302));
        let ended = result.ended.unwrap();
        assert!(ended.contains("end at a redirect"), "{ended}");
    }
    // Neither the other port nor the same origin's target was asked.
    assert_eq!(f.other.hits.load(Ordering::SeqCst), 0);
    assert_eq!(f.server.hits.load(Ordering::SeqCst), 2);
}

/// P4-040: a request still being sent when its session ends is cancelled;
/// one of the person's own goes on.
#[test]
fn ending_the_session_cancels_its_request_in_flight() {
    let mut f = fixture();
    let cx = approve(&mut f, CLASSES);
    let session = cx.agent_session().unwrap().session;
    launched(&mut f, &cx);
    let id = waiting(f.ide.agent_http_send(&cx, "api.http", "Slow").unwrap());
    assert!(f.ide.approve_agent_http(session, id));
    let agents = sent(f.ide.agent_http_send(&cx, "api.http", "Slow").unwrap());
    let doc = f.ide.open_file(&f.root.join("api.http")).unwrap();
    let view = f.ide.http_requests(doc).unwrap();
    let slow = (view.requests.iter())
        .position(|r| r.name.as_deref() == Some("Slow"))
        .unwrap();
    let persons = f.ide.send_http_request(doc, slow).unwrap();
    let hits = Arc::clone(&f.server.hits);
    wait(&mut f.ide, "both requests to arrive", |_| {
        hits.load(Ordering::SeqCst) == 2
    });

    f.ide.end_agent_session(session);
    let state = |ide: &Ide, id: u64| {
        ide.http_history()
            .into_iter()
            .find(|e| e.id.0 == id)
            .unwrap()
            .state
    };
    let seen = Arc::clone(&f.server.seen);
    wait(&mut f.ide, "the connection to close", |ide| {
        state(ide, agents) == HttpState::Cancelled
            && seen.lock().unwrap().iter().any(|l| l == "hung up")
    });
    wait(&mut f.ide, "the cleanup", |ide| {
        ide.agent_sessions().iter().all(|s| s.state.is_closed())
    });
    let report = format!("{:?}", f.ide.agent_session(session).unwrap());
    assert!(
        report.contains(&format!("HTTP request {agents}: cancelled")),
        "{report}"
    );
    assert_eq!(state(&f.ide, persons.0), HttpState::Sending);
    let hung_up = |s: &Server| {
        s.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|l| *l == "hung up")
            .count()
    };
    assert_eq!(hung_up(&f.server), 1);
}

#[test]
fn only_saved_loopback_requests_to_its_own_launch() {
    let mut f = fixture();
    // Without the class.
    let cx = approve(&mut f, &["debug.launch", "debug.breakpoints"]);
    let why = reason(f.ide.agent_http_send(&cx, "api.http", "Echo"));
    assert!(why.contains("http.send"), "{why}");
    f.ide.end_agent_session(cx.agent_session().unwrap().session);
    f.ide.agent_cleanup_at(Instant::now());
    wait(&mut f.ide, "the cleanup", |ide| {
        ide.agent_sessions().iter().all(|s| s.state.is_closed())
    });
    let cx = approve(&mut f, CLASSES);
    // No launch of its own yet.
    let why = reason(f.ide.agent_http_send(&cx, "api.http", "Echo"));
    assert!(why.contains("launch the configuration first"), "{why}");
    launched(&mut f, &cx);
    let cases = [
        ("api.http", "Remote", "loopback"),
        ("api.http", "Nope", "no saved request"),
        ("api/script.apia", "0", "not an .http file"),
        ("../api.http", "Echo", "relative path inside the workspace"),
        ("/etc/hosts", "Echo", "relative path inside the workspace"),
    ];
    for (file, request, why) in cases {
        let got = reason(f.ide.agent_http_send(&cx, file, request));
        assert!(got.contains(why), "{file} {request}: {got}");
    }
    // Unsaved edits in the editor are not what is sent: the saved file is.
    let doc = f.ide.open_file(&f.root.join("api.http")).unwrap();
    f.ide.edit(
        doc,
        ide_core::text::EditCommand::Type("### Typed\nGET http://127.0.0.1:1/typed\n\n".into()),
    );
    let why = reason(f.ide.agent_http_send(&cx, "api.http", "Typed"));
    assert!(why.contains("no saved request"), "{why}");
    assert_eq!(f.server.hits.load(Ordering::SeqCst), 0);
}
