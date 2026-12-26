//! AG-007: agent launches and the agent breakpoint layer (ADR 0077
//! decisions 3 and 4). An agent starts only a chartered configuration at
//! its approved fingerprint, held by its session; one live agent-owned
//! debug session at a time, children included (D4). Its breakpoints are a
//! temporary layer: never saved, sent only to its own sessions, no
//! conditions, expression hit counts or logpoints; the person's
//! conditional breakpoints are withheld; a breakpoint the person removed
//! cannot come back (D5). The person's breakpoints and sessions are never
//! touched.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ide_contracts::wire::{AgentSessionId, CharterBudgets, CharterRequest};
use ide_core::access::{AgentBinding, CallContext, Caller, CancelToken, ContractError, Deadline};
use ide_core::agent_debug::{AgentBreakpointRequest, BreakpointAt, StopCause};
use ide_core::agent_sessions::{OwnedResource, RouteBinding};
use ide_core::config::ConfigPaths;
use ide_core::debug::{DebugTarget, Holder, Resume, SessionState};
use ide_core::languages::LanguageId;
use ide_core::languages::provider::{
    AdapterTransport, CancelToken as ProviderCancel, DebugConfig, DebugRequest, Invocation,
    LanguageProvider, LaunchPlan, ProjectDescriptor, ProjectTarget, ProviderError, ProviderId,
    ProviderRole, TargetKind, TaskDescriptor, TaskPlan, WorkspaceSnapshot,
};
use ide_core::run_sessions::RunMode;
use ide_core::runconfig::{RunConfiguration, RunKind, Scope};
use ide_core::{Ide, IdeOptions, ProjectsState};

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
            adapter_id: "fake".into(),
            adapter_version: None,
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

/// Lines: 2 and 4 are the person's (2 conditional), 5 is `fn work`.
const PROGRAM: &str = "a = 1\nb = 2\nc = 3\nd = 4\nfn work\nprint(d)\n";

struct Fixture {
    _dir: tempfile::TempDir,
    #[cfg_attr(not(unix), allow(dead_code))]
    root: PathBuf,
    program: PathBuf,
    config: PathBuf,
    mode: Arc<Mutex<AdapterMode>>,
    ide: Ide,
}

fn fixture() -> Fixture {
    ide_core::containment::use_test_supervisor();
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(root.join("api")).unwrap();
    fs::write(root.join("api/apia.proj"), "").unwrap();
    let program = root.join("api").join("script.apia");
    fs::write(&program, PROGRAM).unwrap();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        "[ai]\nenabled = true\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\n",
    )
    .unwrap();
    let mode = Arc::new(Mutex::new(AdapterMode::default()));
    let mut options = IdeOptions::new(ConfigPaths::at(&config));
    options.credentials = ide_core::credentials::CredentialChoice::Store(Arc::new(
        ide_core::credentials::MemoryStore::default(),
    ));
    options.extra_extensions = vec![MANIFEST.to_owned()];
    options.providers = vec![Arc::new(FakeLang {
        id: ProviderId::parse("test.apia/p").unwrap(),
        dap: built("ide-debug", "ide-fake-dap"),
        mode: mode.clone(),
    }) as Arc<dyn LanguageProvider>];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let project = match ide.projects() {
        ProjectsState::Ready(report) => report.projects[0].id.clone(),
        _ => unreachable!(),
    };
    for (id, args) in [("script", vec!["one".to_owned()]), ("other", Vec::new())] {
        let mut c = RunConfiguration::new(id, id, RunKind::Launch);
        c.project = Some(project.clone());
        c.program = Some("api/script.apia".into());
        c.args = args;
        ide.save_run_configuration(c, Scope::Private, None).unwrap();
    }
    Fixture {
        _dir: dir,
        root,
        program,
        config,
        mode,
        ide,
    }
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}; sessions {:?}; breakpoints {:?}",
            ide.debug_sessions(),
            ide.breakpoints()
        );
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
    }
}

const RUN: u64 = 7;

fn route() -> RouteBinding {
    RouteBinding {
        provider: "p".into(),
        model: "m".into(),
        endpoint: "http://127.0.0.1:9/v1".into(),
    }
}

/// Approve a charter for the open folder, `script` and the two AG-007
/// classes.
fn approve(ide: &mut Ide, budgets: Option<CharterBudgets>) -> CallContext {
    approve_classes(ide, budgets, &["debug.launch", "debug.breakpoints"])
}

fn approve_classes(
    ide: &mut Ide,
    budgets: Option<CharterBudgets>,
    classes: &[&str],
) -> CallContext {
    let request = CharterRequest {
        roots: ide
            .roots()
            .iter()
            .map(|w| ide_contracts::wire::RootId(w.id().0))
            .collect(),
        configurations: vec!["script".into()],
        tests: Vec::new(),
        classes: classes.iter().map(|c| (*c).to_owned()).collect(),
        budgets,
        purpose: "find the bug".into(),
    };
    let draft = ide.agent_charter_draft(RUN, route(), &request).unwrap();
    let session = ide.approve_agent_charter(draft).unwrap();
    let binding = AgentBinding {
        session,
        generation: ide.agent_session(session).unwrap().generation,
    };
    CallContext::new(
        Caller::Agent {
            run: RUN,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    )
    .in_agent_session(binding)
    .with_route_endpoint("http://127.0.0.1:9/v1")
}

fn session_of(cx: &CallContext) -> AgentSessionId {
    cx.agent_session().unwrap().session
}

fn reason<T: std::fmt::Debug>(result: Result<T, ContractError>) -> String {
    match result {
        Ok(ok) => panic!("allowed: {ok:?}"),
        Err(ContractError::Denied { reason, .. }) => reason,
        Err(other) => format!("{other:?}"),
    }
}

fn at_line(f: &Fixture, line: u32) -> AgentBreakpointRequest {
    AgentBreakpointRequest {
        at: Some(BreakpointAt::Source {
            path: f.program.clone(),
            line,
        }),
        ..Default::default()
    }
}

fn line_of(ide: &Ide, id: u64) -> Option<u32> {
    let session = ide.debug_session_by_id(id)?;
    if *session.state() != SessionState::Stopped {
        return None;
    }
    session.frames().first().map(|f| f.line)
}

fn ended(ide: &Ide, id: u64) -> bool {
    ide.debug_session_by_id(id)
        .is_none_or(|s| !s.state().is_live())
}

/// Continue session `id` from its stop.
fn resume(ide: &mut Ide, id: u64) {
    let session = ide.debug_session_by_id(id).unwrap();
    let thread = session.stop_info().and_then(|s| s.thread).unwrap();
    let stop = session.suspend_generation();
    ide.debug_resume_at(
        DebugTarget::session(id).thread(thread).at_stop(stop),
        Resume::Continue,
    )
    .unwrap();
}

/// The lines session `id` stops at until its program ends.
fn stops(ide: &mut Ide, id: u64) -> Vec<u32> {
    let mut seen = Vec::new();
    loop {
        wait(ide, "a stop or the end", |ide| {
            line_of(ide, id).is_some() || ended(ide, id)
        });
        match line_of(ide, id) {
            Some(line) => {
                seen.push(line);
                resume(ide, id);
                wait(ide, "the resume", |ide| line_of(ide, id) != Some(line));
            }
            None => return seen,
        }
    }
}

/// P4-037: a page under the debugger is the person's own action, even with
/// its configuration in the charter.
#[test]
fn an_agent_opens_no_page_in_a_browser() {
    let mut f = fixture();
    let mut page = f.ide.run_configuration("script").unwrap().config.clone();
    page.kind = RunKind::Page;
    page.program = None;
    page.args = Vec::new();
    page.browser = Some("http://localhost:5173/".into());
    f.ide
        .save_run_configuration(page, Scope::Private, Some("script"))
        .unwrap();
    let cx = approve(&mut f.ide, None);
    let why = reason(f.ide.agent_debug_launch(&cx, "script"));
    assert!(why.contains("only the person may do"), "{why}");
    assert!(f.ide.debug_sessions().is_empty());
}

fn person_breakpoints(f: &mut Fixture) {
    f.ide
        .set_breakpoint(
            &f.program,
            2,
            ide_core::debug::BreakpointOptions {
                condition: Some("true".into()),
                ..Default::default()
            },
            true,
        )
        .unwrap();
    f.ide.toggle_breakpoint(&f.program, 4).unwrap();
}

#[test]
fn an_agent_launches_only_a_chartered_unchanged_configuration_held_by_its_session() {
    let mut f = fixture();
    let cx = approve(&mut f.ide, None);
    let session = session_of(&cx);

    // Not in the charter: refused, nothing starts.
    let why = reason(f.ide.agent_debug_launch(&cx, "other"));
    assert!(why.contains("charter"), "{why}");
    assert!(f.ide.debug_sessions().is_empty());

    let id = f.ide.agent_debug_launch(&cx, "script").unwrap();
    assert_eq!(
        f.ide.debug_holder(id),
        Some(Holder::AgentSession(session.0))
    );
    let view = f.ide.agent_session(session).unwrap();
    assert!(view.ledger.contains(&OwnedResource::DebugSession(id)));
    // The person's view does not follow an agent's session.
    assert_eq!(f.ide.debug_label(), None);

    // One live agent-owned debug session at a time (D4).
    let why = reason(f.ide.agent_debug_launch(&cx, "script"));
    assert!(why.contains("DebugSessions"), "{why}");
    assert_eq!(f.ide.debug_sessions().len(), 1);
    assert_eq!(stops(&mut f.ide, id), Vec::<u32>::new());

    // A configuration edited after approval is refused, saying so.
    let mut changed = f.ide.run_configuration("script").unwrap().config.clone();
    changed.args = vec!["two".into()];
    f.ide
        .save_run_configuration(changed, Scope::Private, None)
        .unwrap();
    let why = reason(f.ide.agent_debug_launch(&cx, "script"));
    assert!(why.contains("changed since"), "{why}");
}

#[test]
fn an_untrusted_folder_or_ai_switched_off_refuses_every_agent_debug_operation() {
    let mut f = fixture();
    let cx = approve(&mut f.ide, None);
    f.ide.set_workspace_trust(false).unwrap();
    assert!(f.ide.agent_debug_launch(&cx, "script").is_err());
    assert!(f.ide.agent_set_breakpoint(&cx, at_line(&f, 3)).is_err());
    assert!(f.ide.debug_sessions().is_empty());

    let mut f = fixture();
    let cx = approve(&mut f.ide, None);
    f.ide.set_ai_enabled(false);
    assert!(f.ide.agent_debug_launch(&cx, "script").is_err());
    assert!(f.ide.agent_set_breakpoint(&cx, at_line(&f, 3)).is_err());
    assert!(f.ide.debug_sessions().is_empty());
    assert!(f.ide.agent_breakpoints(session_of(&cx)).is_empty());
}

#[test]
fn agent_breakpoints_refuse_code_in_the_debuggee_and_the_persons_places() {
    let mut f = fixture();
    person_breakpoints(&mut f);
    let cx = approve(&mut f.ide, None);
    for (asked, expect) in [
        (
            AgentBreakpointRequest {
                condition: Some("d == 4".into()),
                ..at_line(&f, 3)
            },
            "no condition",
        ),
        (
            AgentBreakpointRequest {
                hit_condition: Some("> 2".into()),
                ..at_line(&f, 3)
            },
            "plain positive number",
        ),
        (
            AgentBreakpointRequest {
                hit_condition: Some("0".into()),
                ..at_line(&f, 3)
            },
            "between 1",
        ),
        (
            AgentBreakpointRequest {
                log_message: Some("d is {d}".into()),
                ..at_line(&f, 3)
            },
            "logpoints",
        ),
        (at_line(&f, 0), "lines start at 1"),
        (at_line(&f, 4), "the person has a breakpoint"),
        (at_line(&f, 2), "the person has a breakpoint"),
        (AgentBreakpointRequest::default(), "name a line"),
    ] {
        let why = reason(f.ide.agent_set_breakpoint(&cx, asked.clone()));
        assert!(why.contains(expect), "{asked:?}: {why}");
    }
    // Outside every open folder: refused by the access check.
    let outside = f.config.join("elsewhere.apia");
    fs::write(&outside, PROGRAM).unwrap();
    assert!(
        f.ide
            .agent_set_breakpoint(
                &cx,
                AgentBreakpointRequest {
                    at: Some(BreakpointAt::Source {
                        path: outside,
                        line: 1,
                    }),
                    ..Default::default()
                },
            )
            .is_err()
    );
    // A plain hit count is fine; the same place twice is not.
    let id = f
        .ide
        .agent_set_breakpoint(
            &cx,
            AgentBreakpointRequest {
                hit_condition: Some(" 2 ".into()),
                ..at_line(&f, 3)
            },
        )
        .unwrap();
    let why = reason(f.ide.agent_set_breakpoint(&cx, at_line(&f, 3)));
    assert!(why.contains("already has"), "{why}");
    let set = f.ide.agent_breakpoints(session_of(&cx));
    assert_eq!(set.len(), 1);
    assert_eq!((set[0].id, set[0].hit_count), (id, Some(2)));
}

#[test]
fn the_breakpoint_budget_holds_and_an_agents_own_removal_frees_it() {
    let mut f = fixture();
    let budgets = CharterBudgets {
        breakpoints: 1,
        ..CharterBudgets::default()
    };
    let cx = approve(&mut f.ide, Some(budgets));
    let first = f.ide.agent_set_breakpoint(&cx, at_line(&f, 3)).unwrap();
    assert!(f.ide.agent_set_breakpoint(&cx, at_line(&f, 1)).is_err());
    f.ide.agent_remove_breakpoint(&cx, first).unwrap();
    // The agent's own removal does not stick: it may set it again.
    f.ide.agent_set_breakpoint(&cx, at_line(&f, 3)).unwrap();
    let why = reason(f.ide.agent_remove_breakpoint(&cx, 999));
    assert!(!why.is_empty());
}

#[test]
fn the_layer_reaches_only_the_agents_session_and_the_persons_breakpoints_stay_byte_identical() {
    let mut f = fixture();
    person_breakpoints(&mut f);
    let saved = fs::read(f.config.join("breakpoints.toml")).unwrap();
    let before = f.ide.breakpoints().clone();
    let cx = approve(&mut f.ide, None);
    let session = session_of(&cx);
    // The conditional one is withheld from the agent's sessions, and the
    // agent is told which.
    assert_eq!(
        f.ide.agent_withheld_breakpoints(session),
        [BreakpointAt::Source {
            path: f.program.clone(),
            line: 2
        }]
    );

    // The person's session runs while the agent sets breakpoints.
    let person_run = f
        .ide
        .start_run_configuration("other", RunMode::Debug)
        .unwrap();
    let person = f.ide.run_session(&person_run).unwrap().components[0]
        .debug
        .unwrap();
    wait(&mut f.ide, "the person's first stop", |ide| {
        line_of(ide, person) == Some(2)
    });
    f.ide.agent_set_breakpoint(&cx, at_line(&f, 3)).unwrap();
    f.ide
        .agent_set_breakpoint(
            &cx,
            AgentBreakpointRequest {
                at: Some(BreakpointAt::Function {
                    name: "work".into(),
                }),
                ..Default::default()
            },
        )
        .unwrap();

    let agent = f.ide.agent_debug_launch(&cx, "script").unwrap();
    // Agent: its own (3, function at 5) and the person's plain one (4);
    // never the person's conditional one (2).
    assert_eq!(stops(&mut f.ide, agent), [3, 4, 5]);
    assert_eq!(
        f.ide.agent_stop_cause(session, &f.program, 3),
        StopCause::AgentBreakpoint(1)
    );
    assert_eq!(
        f.ide.agent_stop_cause(session, &f.program, 4),
        StopCause::UserBreakpoint
    );
    assert_eq!(
        f.ide.agent_stop_cause(session, &f.program, 1),
        StopCause::Other
    );
    // Person: from 2 on, only theirs (4); never 3 or 5.
    resume(&mut f.ide, person);
    assert_eq!(stops(&mut f.ide, person), [4]);

    assert_eq!(f.ide.breakpoints(), &before);
    assert_eq!(fs::read(f.config.join("breakpoints.toml")).unwrap(), saved);
}

#[test]
fn a_breakpoint_the_person_removed_cannot_come_back_even_by_another_path() {
    let mut f = fixture();
    let cx = approve(&mut f.ide, None);
    let session = session_of(&cx);
    let id = f.ide.agent_set_breakpoint(&cx, at_line(&f, 3)).unwrap();
    // The person disables it: the agent cannot see it stop there.
    assert!(f.ide.set_agent_breakpoint_enabled(session, id, false));
    assert_eq!(
        f.ide.agent_stop_cause(session, &f.program, 3),
        StopCause::Other
    );
    assert!(f.ide.remove_agent_breakpoint(session, id));
    assert!(f.ide.agent_breakpoints(session).is_empty());
    let why = reason(f.ide.agent_set_breakpoint(&cx, at_line(&f, 3)));
    assert!(why.contains("the person removed"), "{why}");
    #[cfg(unix)]
    {
        let link = f.root.join("api/link.apia");
        std::os::unix::fs::symlink(&f.program, &link).unwrap();
        let why = reason(f.ide.agent_set_breakpoint(
            &cx,
            AgentBreakpointRequest {
                at: Some(BreakpointAt::Source {
                    path: link,
                    line: 3,
                }),
                ..Default::default()
            },
        ));
        assert!(why.contains("the person removed"), "{why}");
    }
    // Other places are still fine.
    f.ide.agent_set_breakpoint(&cx, at_line(&f, 1)).unwrap();
}

#[test]
fn a_child_session_counts_against_the_one_live_agent_debug_session() {
    let mut f = fixture();
    {
        let mut mode = f.mode.lock().unwrap();
        mode.args = vec!["--server".into(), "--child".into()];
        mode.server = true;
    }
    let cx = approve(&mut f.ide, None);
    let session = session_of(&cx);
    let parent = f.ide.agent_debug_launch(&cx, "script").unwrap();
    wait(&mut f.ide, "the child's refusal", |ide| {
        ide.debug_session_by_id(parent).is_some_and(|s| {
            s.console()
                .any(|l| l.text.contains("A child session was not started"))
        })
    });
    assert_eq!(f.ide.debug_sessions().len(), 1);
    let view = f.ide.agent_session(session).unwrap();
    assert_eq!(
        view.ledger
            .iter()
            .filter(|r| matches!(r, OwnedResource::DebugSession(_)))
            .count(),
        1
    );
    f.ide.debug_stop_session(parent);
    wait(&mut f.ide, "the end", |ide| ended(ide, parent));
}

#[test]
fn takeover_keeps_the_agents_breakpoints_labelled_in_the_handed_sessions_and_never_saves_them() {
    let mut f = fixture();
    person_breakpoints(&mut f);
    let saved = fs::read(f.config.join("breakpoints.toml")).unwrap();
    let cx = approve(&mut f.ide, None);
    let session = session_of(&cx);
    f.ide.agent_set_breakpoint(&cx, at_line(&f, 3)).unwrap();
    f.ide.agent_set_breakpoint(&cx, at_line(&f, 6)).unwrap();
    let agent = f.ide.agent_debug_launch(&cx, "script").unwrap();
    wait(&mut f.ide, "the agent's stop", |ide| {
        line_of(ide, agent) == Some(3)
    });
    f.ide.take_over_agent_session(session).unwrap();
    assert_eq!(f.ide.debug_holder(agent), Some(Holder::Person));
    assert!(f.ide.agent_breakpoints(session).is_empty());
    let kept = f.ide.kept_agent_breakpoints();
    assert_eq!(
        kept.iter()
            .map(|(from, b)| (*from, b.id))
            .collect::<Vec<_>>(),
        [(session, 1), (session, 2)]
    );
    let report = f.ide.agent_session(session).unwrap().cleanup_report;
    // The adapter's tree was handed over through its supervisor (ADR
    // 0102), with whatever limits remain named.
    assert!(
        report
            .iter()
            .any(|l| l.starts_with(&format!("debug session {agent}: handed to you"))),
        "{report:?}"
    );
    assert!(
        report.iter().any(|l| l.contains("breakpoint 1 at")
            && l.contains(&format!("labelled from agent session {}", session.0))),
        "{report:?}"
    );
    // The program does not change under the person's hands: the kept
    // agent breakpoint at 6 still stops it, beside the person's 4.
    // Removing a kept one (or keeping it as the person's own) is the
    // person's choice; nothing is saved.
    f.ide
        .release_kept_agent_breakpoint(session, 1, false)
        .unwrap();
    assert_eq!(stops(&mut f.ide, agent), [3, 4, 6]);
    assert_eq!(fs::read(f.config.join("breakpoints.toml")).unwrap(), saved);
    // Once the handed session ends, the kept set goes with it.
    f.ide.poll(Instant::now());
    assert!(f.ide.kept_agent_breakpoints().is_empty());
}

#[test]
fn a_kept_breakpoint_the_person_keeps_becomes_their_own_and_is_saved() {
    let mut f = fixture();
    let cx = approve(&mut f.ide, None);
    let session = session_of(&cx);
    f.ide
        .agent_set_breakpoint(
            &cx,
            AgentBreakpointRequest {
                hit_condition: Some("1".into()),
                ..at_line(&f, 3)
            },
        )
        .unwrap();
    let agent = f.ide.agent_debug_launch(&cx, "script").unwrap();
    wait(&mut f.ide, "the agent's stop", |ide| {
        line_of(ide, agent) == Some(3)
    });
    f.ide.take_over_agent_session(session).unwrap();
    f.ide
        .release_kept_agent_breakpoint(session, 1, true)
        .unwrap();
    assert!(f.ide.kept_agent_breakpoints().is_empty());
    let mine = f.ide.breakpoint(&f.program, 3).unwrap();
    assert_eq!(mine.options.hit_condition.as_deref(), Some("1"));
    let saved = fs::read_to_string(f.config.join("breakpoints.toml")).unwrap();
    assert!(saved.contains("script.apia"), "{saved}");
    f.ide.debug_stop_session(agent);
    wait(&mut f.ide, "the end", |ide| ended(ide, agent));
}

#[test]
fn takeover_with_no_live_debug_session_removes_the_agents_breakpoints() {
    let mut f = fixture();
    let cx = approve(&mut f.ide, None);
    let session = session_of(&cx);
    f.ide.agent_set_breakpoint(&cx, at_line(&f, 3)).unwrap();
    f.ide.take_over_agent_session(session).unwrap();
    assert!(f.ide.kept_agent_breakpoints().is_empty());
    let report = f.ide.agent_session(session).unwrap().cleanup_report;
    assert!(
        report
            .iter()
            .any(|l| l.contains("breakpoint 1 at") && l.contains("removed with the session")),
        "{report:?}"
    );
    assert!(f.ide.breakpoints().is_empty());
}

#[test]
fn ending_the_session_removes_its_breakpoints_and_stops_only_its_own_debug_session() {
    let mut f = fixture();
    person_breakpoints(&mut f);
    let saved = fs::read(f.config.join("breakpoints.toml")).unwrap();
    let person_run = f
        .ide
        .start_run_configuration("other", RunMode::Debug)
        .unwrap();
    let person = f.ide.run_session(&person_run).unwrap().components[0]
        .debug
        .unwrap();
    wait(&mut f.ide, "the person's stop", |ide| {
        line_of(ide, person) == Some(2)
    });
    let cx = approve(&mut f.ide, None);
    let session = session_of(&cx);
    f.ide.agent_set_breakpoint(&cx, at_line(&f, 3)).unwrap();
    let agent = f.ide.agent_debug_launch(&cx, "script").unwrap();
    wait(&mut f.ide, "the agent's stop", |ide| {
        line_of(ide, agent) == Some(3)
    });
    f.ide.end_agent_session(session);
    wait(&mut f.ide, "cleanup", |ide| {
        ended(ide, agent)
            && ide
                .agent_session(session)
                .is_none_or(|v| v.ledger.is_empty())
    });
    assert!(f.ide.agent_breakpoints(session).is_empty());
    assert_eq!(
        line_of(&f.ide, person),
        Some(2),
        "the person's session stays"
    );
    resume(&mut f.ide, person);
    assert_eq!(stops(&mut f.ide, person), [4]);
    assert_eq!(fs::read(f.config.join("breakpoints.toml")).unwrap(), saved);
}

/// AG-020, test 27: a build would replace the program the person debugs.
#[test]
fn an_agents_build_is_refused_while_the_person_debugs_and_disturbs_nothing() {
    let mut f = fixture();
    person_breakpoints(&mut f);
    let run = f
        .ide
        .start_run_configuration("other", RunMode::Debug)
        .unwrap();
    let person = f.ide.run_session(&run).unwrap().components[0]
        .debug
        .unwrap();
    wait(&mut f.ide, "the person's stop", |ide| {
        line_of(ide, person) == Some(2)
    });
    let shown = f.ide.debug_session().map(|s| s.adapter_pid());
    let open: Vec<PathBuf> = f.ide.documents().map(|d| d.path.clone()).collect();
    let cx = approve_classes(&mut f.ide, None, &["build.run"]);
    let why = reason(f.ide.agent_build_run(&cx, "script"));
    assert!(why.contains("being debugged"), "{why}");
    assert_eq!(line_of(&f.ide, person), Some(2));
    assert_eq!(f.ide.debug_session().map(|s| s.adapter_pid()), shown);
    let now: Vec<PathBuf> = f.ide.documents().map(|d| d.path.clone()).collect();
    assert_eq!(now, open);
    assert!(f.ide.task_runs().is_empty());
    resume(&mut f.ide, person);
    assert_eq!(stops(&mut f.ide, person), [4]);
}

#[test]
fn the_run_record_follows_a_takeover_and_rerun_last_never_stops_an_agents_run() {
    // AG-011 review F9.
    let mut f = fixture();
    person_breakpoints(&mut f);
    // The person's last run is "script" too.
    let mine = f
        .ide
        .start_run_configuration("script", RunMode::Debug)
        .unwrap();
    let person = f.ide.run_session(&mine).unwrap().components[0]
        .debug
        .unwrap();
    f.ide.debug_stop_session(person);
    wait(&mut f.ide, "the person's end", |ide| ended(ide, person));
    let cx = approve(&mut f.ide, None);
    let session = session_of(&cx);
    let agent = f.ide.agent_debug_launch(&cx, "script").unwrap();
    let agent_run = |ide: &Ide| {
        ide.run_sessions()
            .iter()
            .find(|s| s.components.iter().any(|c| c.debug == Some(agent)))
            .map(|s| (s.id.clone(), s.holder))
    };
    let (run_id, holder) = agent_run(&f.ide).expect("the agent's run record");
    assert_eq!(holder, Holder::AgentSession(session.0));

    // The person's Rerun starts the person's configuration again and
    // leaves the agent's run of it alone.
    let again = f.ide.rerun_last().unwrap();
    assert_ne!(again, run_id);
    assert!(!ended(&f.ide, agent), "the agent's session stays");
    let rerun = f.ide.run_session(&again).unwrap().components[0]
        .debug
        .unwrap();
    f.ide.debug_stop_session(rerun);
    wait(&mut f.ide, "the rerun's end", |ide| ended(ide, rerun));

    // Takeover moves the run record with the debug session, in one step.
    f.ide.take_over_agent_session(session).unwrap();
    assert_eq!(f.ide.debug_holder(agent), Some(Holder::Person));
    assert_eq!(agent_run(&f.ide).unwrap().1, Holder::Person);
    let report = f.ide.agent_session(session).unwrap().cleanup_report;
    assert!(
        report
            .iter()
            .any(|l| l.contains("run session: handed to you")),
        "{report:?}"
    );
    // From now on Rerun treats it as the person's own.
    f.ide.rerun_last().unwrap();
    wait(&mut f.ide, "the handed session's end", |ide| {
        ended(ide, agent)
    });
}

/// Residual records (ADR 0102 section 2): a live agent tree is recorded in
/// the cache; a tree an earlier session could not confirm gone blocks
/// agent debugging until the person confirms it.
#[cfg(unix)]
#[test]
fn an_unconfirmed_tree_from_an_earlier_session_blocks_agent_debugging_until_confirmed() {
    use ide_process::contained::residual::{Fields, Record, State};
    let mut f = fixture();
    let records = f.config.join("cache").join("agent-trees");
    // What a crash during a takeover leaves: never killed, only reported.
    drop(
        Record::create(
            &records,
            Fields {
                tree: "0123abcd".into(),
                state: State::Transferring,
                generation: 2,
                supervisor: (i32::MAX as u32 - 1, 1),
                root: (i32::MAX as u32 - 2, 1),
                cgroup: None,
            },
        )
        .unwrap(),
    );
    let cx = approve(&mut f.ide, None);
    let why = reason(f.ide.agent_debug_launch(&cx, "script"));
    assert!(
        why.contains("confirm") && why.contains("takeover was interrupted"),
        "{why}"
    );
    assert!(f.ide.debug_sessions().is_empty());
    let residuals = f.ide.agent_residuals();
    assert_eq!(residuals.len(), 1);
    assert!(!f.ide.confirm_agent_residual("ffff"));
    assert!(f.ide.confirm_agent_residual("0123abcd"));
    assert!(f.ide.agent_residuals().is_empty());

    // Now it starts, recorded while it runs.
    let id = f.ide.agent_debug_launch(&cx, "script").unwrap();
    let recs = || {
        fs::read_dir(&records)
            .map(|d| {
                d.flatten()
                    .filter(|e| e.path().extension().is_some_and(|x| x == "rec"))
                    .count()
            })
            .unwrap_or(0)
    };
    assert_eq!(recs(), 1, "the adapter's tree is recorded");
    f.ide.debug_stop_session(id);
    wait(&mut f.ide, "the record to go after cleanup", |_| {
        recs() == 0
    });
}
