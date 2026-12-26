//! AG-004: the charter rule inside the one access check (ADR 0053, 0076,
//! 0077). Decision table over caller, session binding, generation, class,
//! ownership, budget, trust and epoch; forged and replayed contexts;
//! nested calls; commands and their agent operation descriptors; every
//! existing agent tool inside a session; effective configuration
//! fingerprints. Every debugger class stays denied to agents.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_contracts::wire::{CharterBudgets, CharterRequest, OperationClass};
use ide_core::access::{
    AccessClass, AgentBinding, AuditOutcome, CallContext, Caller, CancelToken, ContractError,
    Deadline, Privilege, Request, Sensitivity, agent_class_allowed, agent_class_allowed_in,
};
use ide_core::agent_sessions::{AgentSessionState, OwnedResource, RouteBinding};
use ide_core::ai_tools::{AgentTools, ToolSession};
use ide_core::commands::AGENT_OPERATIONS;
use ide_core::config::ConfigPaths;
use ide_core::runconfig::{PlatformOverride, Scope};
use ide_core::{Ide, IdeOptions};

const SHARED: &str = r#"
version = 1

[[configuration]]
id = "api"
name = "API"
type = "custom"
program = "dotnet"
args = ["run"]

[[configuration]]
id = "web"
name = "Frontend"
type = "custom"
program = "npm"
args = ["run", "dev"]

[[configuration]]
id = "both"
name = "Both"
type = "compound"
components = [
  { configuration = "api" },
  { configuration = "web", after = ["api"] },
]
"#;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(ai: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(root.join(".sorite")).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join(".sorite/run.toml"), SHARED).unwrap();
    fs::write(
        root.join("src/lib.rs"),
        "pub fn add(a: i32, b: i32) -> i32 { a + b }\n",
    )
    .unwrap();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        format!("[ai]\nenabled = {ai}\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\n"),
    )
    .unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.set_workspace_sharing(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while ide.run_configuration("both").is_none() {
        assert!(Instant::now() < deadline, "configurations never loaded");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

const RUN: u64 = 7;

fn agent(run: u64) -> Caller {
    Caller::Agent {
        run,
        provider: "p".into(),
        model: "m".into(),
    }
}

fn route() -> RouteBinding {
    RouteBinding {
        provider: "p".into(),
        model: "m".into(),
        endpoint: "http://127.0.0.1:9/v1".into(),
    }
}

/// Approve a charter for `run` with `classes`, over the open folder.
fn approve(ide: &mut Ide, run: u64, route: RouteBinding, classes: &[&str]) -> AgentBinding {
    let request = CharterRequest {
        roots: ide
            .roots()
            .iter()
            .map(|w| ide_contracts::wire::RootId(w.id().0))
            .collect(),
        configurations: vec!["api".into(), "web".into(), "both".into()],
        tests: Vec::new(),
        classes: classes.iter().map(|c| (*c).to_owned()).collect(),
        budgets: None,
        purpose: "find the bug".into(),
    };
    let draft = ide.agent_charter_draft(run, route, &request).unwrap();
    let session = ide.approve_agent_charter(draft).unwrap();
    AgentBinding {
        session,
        generation: ide.agent_session(session).unwrap().generation,
    }
}

fn in_session(run: u64, binding: AgentBinding) -> CallContext {
    CallContext::new(agent(run), CancelToken::new(), Deadline::NONE)
        .in_agent_session(binding)
        .with_route_endpoint("http://127.0.0.1:9/v1")
}

fn outside(run: u64) -> CallContext {
    CallContext::new(agent(run), CancelToken::new(), Deadline::NONE)
}

fn reason(result: Result<impl std::fmt::Debug, ContractError>) -> String {
    match result {
        Ok(ok) => panic!("allowed: {ok:?}"),
        Err(ContractError::Denied { reason, .. }) => reason,
        Err(other) => format!("{other:?}"),
    }
}

const ALL: &[&str] = &[
    "debug.observe",
    "debug.observe.user",
    "debug.launch",
    "debug.breakpoints",
    "debug.execution",
    "debug.disassembly",
    "debug.terminate",
    "prediction.compare",
    "tests.run",
    "profile.capture",
    "artifacts.inspect",
    "http.send",
];

/// The access decisions (AG-006, 2026-12-18; normal sessions, 2026-12-22):
/// where agent debugging is unavailable (macOS product builds) agents get
/// no operation class; where it is available (Linux, Windows, test builds)
/// only the classes of the packages that have landed (AG-007 to AG-009,
/// `tests.run` with AG-013, `profile.capture` and `artifacts.inspect`
/// with AG-014, `http.send` with AG-017, `build.run` with AG-020).
#[test]
fn agents_get_only_landed_classes_and_none_where_unavailable() {
    for class in OperationClass::ALL {
        assert!(!agent_class_allowed_in(class, false), "{}", class.id());
    }
    let available: Vec<&str> = OperationClass::ALL
        .into_iter()
        .filter(|c| agent_class_allowed_in(*c, true))
        .map(|c| c.id())
        .collect();
    assert_eq!(
        available,
        [
            "debug.observe",
            "debug.observe.user",
            "debug.launch",
            "debug.breakpoints",
            "debug.execution",
            "debug.disassembly",
            "debug.terminate",
            "prediction.compare",
            "tests.run",
            "profile.capture",
            "artifacts.inspect",
            "http.send",
            "build.run",
        ]
    );
    const {
        assert!(
            ide_core::access::AGENT_TEST_BUILD,
            "tests run in a test build"
        )
    };
    const {
        assert!(
            ide_core::access::AGENT_DEBUG_PLATFORM
                == cfg!(any(target_os = "linux", target_os = "windows")),
            "authorised on Linux and Windows only"
        )
    };
    for class in OperationClass::ALL {
        assert_eq!(
            agent_class_allowed(class),
            agent_class_allowed_in(class, true)
        );
    }
}

/// The decision table: each row is one layer of the rule, in the order the
/// check applies them, with the refusal that layer gives.
#[test]
fn the_charter_rule_decides_layer_by_layer() {
    let mut f = fixture(true);
    let only_observe = approve(&mut f.ide, RUN, route(), &["debug.observe"]);
    let owned = OwnedResource::DebugSession(41);
    f.ide
        .agent_own_for_test(only_observe.session, owned.clone())
        .unwrap();
    let cx = in_session(RUN, only_observe);
    let op = |class| {
        Request::new(AccessClass::Privileged(Privilege::DebuggerControl)).agent_operation(class)
    };

    // Class not in the charter.
    let r = reason(f.ide.agent_call(
        &cx,
        op(OperationClass::DebugExecution).acting_on(&owned),
        "next",
    ));
    assert!(r.contains("does not allow debug.execution"), "{r}");
    // In the charter, but on something the session does not own.
    let theirs = OwnedResource::DebugSession(1);
    let r = reason(f.ide.agent_call(
        &cx,
        op(OperationClass::DebugObserve).acting_on(&theirs),
        "stack",
    ));
    assert!(r.contains("does not own"), "{r}");
    // In the charter, owned, but no target named at all.
    let r = reason(
        f.ide
            .agent_call(&cx, op(OperationClass::DebugObserve), "stack"),
    );
    assert!(r.contains("does not own"), "{r}");
    // Everything holds: allowed here (AG-008), never where agent
    // debugging is unavailable (checked class by class above).
    f.ide
        .agent_call(
            &cx,
            op(OperationClass::DebugObserve).acting_on(&owned),
            "stack",
        )
        .unwrap();
    assert!(!agent_class_allowed_in(OperationClass::DebugObserve, false));
    // A debugger read without an operation class is the person's session.
    let r = reason(f.ide.agent_call(
        &cx,
        Request::new(AccessClass::Query(Sensitivity::Debugger)),
        "snapshot",
    ));
    assert!(r.contains("does not allow debug.observe.user"), "{r}");
    // Reads and proposals inside the charter's folder keep today's rule.
    let file = f.root.join("src/lib.rs");
    f.ide
        .agent_call(
            &cx,
            Request::new(AccessClass::Query(Sensitivity::Content)).at(&file),
            "read",
        )
        .unwrap();
    f.ide
        .agent_call(
            &cx,
            Request::new(AccessClass::Proposal).at(&file),
            "propose",
        )
        .unwrap();
    // Tasks other than the charter's test runs are not reachable.
    let r = reason(f.ide.agent_call(
        &cx,
        Request::new(AccessClass::Privileged(Privilege::Process)),
        "run_task",
    ));
    assert!(r.contains("tasks run only through the charter"), "{r}");
    // Commands stay denied.
    let r = reason(
        f.ide
            .agent_call(&cx, Request::new(AccessClass::Command), "cmd"),
    );
    assert!(r.contains("cannot run commands"), "{r}");
    // Outside the charter's folders.
    let outside_file = f._dir.path().join("elsewhere.rs");
    let r = reason(f.ide.agent_call(
        &cx,
        Request::new(AccessClass::Query(Sensitivity::Content)).at(&outside_file),
        "read",
    ));
    assert!(r.contains("outside the open folders"), "{r}");

    // Sharing off: the read is refused by the folder, as today.
    f.ide.set_workspace_sharing(false).unwrap();
    // Trust and sharing changes move the epoch: the session ends (it
    // drains, as it still owns a debug session for AG-005 to clean up).
    assert_eq!(
        f.ide.agent_session(only_observe.session).unwrap().state,
        AgentSessionState::Draining(ide_core::agent_sessions::EndReason::Revoked(
            ide_core::agent_sessions::Revocation::PermissionEpoch
        ))
    );
    let r = reason(f.ide.agent_call(
        &cx,
        Request::new(AccessClass::Query(Sensitivity::Content)).at(&file),
        "read",
    ));
    // The transition moved the generation: the call is stale first.
    assert_eq!(r, "Stale");
    let now = AgentBinding {
        generation: f
            .ide
            .agent_session(only_observe.session)
            .unwrap()
            .generation,
        ..only_observe
    };
    let r = reason(f.ide.agent_call(
        &in_session(RUN, now),
        Request::new(AccessClass::Query(Sensitivity::Content)).at(&file),
        "read",
    ));
    assert!(r.contains("is Draining"), "{r}");

    // Every one of those calls is in both audits.
    let audit = f.ide.access_audit();
    let mine: Vec<_> = audit
        .iter()
        .filter(|e| {
            e.agent_session
                .is_some_and(|b| b.session == only_observe.session)
        })
        .collect();
    assert!(mine.len() >= 10, "{}", mine.len());
    assert!(
        mine.iter()
            .any(|e| e.operation == Some(OperationClass::DebugObserve))
    );
    let records = f.ide.agent_session(only_observe.session).unwrap().audit;
    assert!(records.len() >= 10);
}

#[test]
fn budgets_and_generation_are_checked_in_the_access_check() {
    let mut f = fixture(true);
    let request = CharterRequest {
        roots: vec![ide_contracts::wire::RootId(f.ide.roots()[0].id().0)],
        configurations: Vec::new(),
        tests: Vec::new(),
        classes: Vec::new(),
        budgets: Some(CharterBudgets {
            operations: 2,
            ..CharterBudgets::default()
        }),
        purpose: String::new(),
    };
    let draft = f.ide.agent_charter_draft(RUN, route(), &request).unwrap();
    let session = f.ide.approve_agent_charter(draft).unwrap();
    let binding = AgentBinding {
        session,
        generation: 1,
    };
    let file = f.root.join("src/lib.rs");
    let read = Request::new(AccessClass::Query(Sensitivity::Content)).at(&file);
    let cx = in_session(RUN, binding);
    f.ide.agent_call(&cx, read, "read").unwrap();

    // An older generation is stale, and recorded as such.
    f.ide.interrupt_agent_session(session, true).unwrap();
    f.ide.resume_agent_session(session).unwrap();
    assert_eq!(
        f.ide.agent_call(&cx, read, "read").unwrap_err(),
        ContractError::Stale
    );
    assert!(
        f.ide
            .access_audit()
            .iter()
            .any(|e| e.agent_session == Some(binding) && e.outcome == AuditOutcome::Stale)
    );
    let cx = in_session(
        RUN,
        AgentBinding {
            session,
            generation: 3,
        },
    );
    // A cancelled call is refused and recorded as cancelled.
    let cancelled = in_session(
        RUN,
        AgentBinding {
            session,
            generation: 3,
        },
    );
    cancelled.cancel().cancel();
    assert_eq!(
        f.ide.agent_call(&cancelled, read, "read").unwrap_err(),
        ContractError::Cancelled
    );
    f.ide.agent_call(&cx, read, "read").unwrap();
    // The operations budget (2) is used up: the next call ends the session.
    assert!(matches!(
        f.ide.agent_call(&cx, read, "read").unwrap_err(),
        ContractError::Limit { .. }
    ));
    assert!(matches!(
        f.ide.agent_session(session).unwrap().state,
        AgentSessionState::Closed(_)
    ));
}

#[test]
fn forged_replayed_and_lost_contexts_are_refused() {
    let mut f = fixture(true);
    let mine = approve(&mut f.ide, RUN, route(), ALL);
    let other = approve(&mut f.ide, RUN + 1, route(), ALL);
    let file = f.root.join("src/lib.rs");
    let read = Request::new(AccessClass::Query(Sensitivity::Content)).at(&file);

    // Run 7 naming run 8's session: refused, and run 8's session is not
    // charged for it.
    let before = f.ide.agent_session(other.session).unwrap().counters;
    let r = reason(f.ide.agent_call(&in_session(RUN, other), read, "read"));
    assert!(r.contains("belongs to another run"), "{r}");
    assert_eq!(f.ide.agent_session(other.session).unwrap().counters, before);

    // A session that never existed.
    let bogus = AgentBinding {
        session: ide_contracts::wire::AgentSessionId(999),
        generation: 1,
    };
    let r = reason(f.ide.agent_call(&in_session(RUN, bogus), read, "read"));
    assert!(r.contains("no such agent session"), "{r}");

    // A call of run 7 that dropped its session context (a nested call
    // that lost it, or a direct call around the session).
    let r = reason(f.ide.check(&outside(RUN), read));
    assert!(r.contains("lost its agent session context"), "{r}");
    // A run with no session keeps today's rule.
    f.ide.check(&outside(RUN + 5), read).unwrap();

    // A binding on a call that is not the agent's (the person's caller
    // carrying an agent session): refused, never a way around the agent
    // checks (AG-011 review F5).
    let person = ide_core::access::user().in_agent_session(mine);
    let r = reason(f.ide.check(&person, read));
    assert!(r.contains("only for the agent's own calls"), "{r}");
    let r = reason(f.ide.agent_call(&person, read, "read"));
    assert!(r.contains("only for the agent's own calls"), "{r}");

    // An agent operation outside any session.
    let op = Request::new(AccessClass::Privileged(Privilege::DebuggerControl))
        .agent_operation(OperationClass::DebugObserve);
    let r = reason(f.ide.check(&outside(RUN + 5), op));
    assert!(r.contains("only in an agent session"), "{r}");

    // Nested calls carry the binding through every delegate: the same
    // decision, never wider.
    let nested = in_session(RUN, mine)
        .delegate(Caller::FirstParty("debugger"), Deadline::NONE)
        .unwrap()
        .delegate(Caller::FirstParty("commands"), Deadline::NONE)
        .unwrap();
    assert_eq!(nested.agent_session(), Some(mine));
    f.ide.agent_call(&nested, read, "read").unwrap();
    let r = reason(
        f.ide
            .agent_call(&nested, op.acting_on(&OwnedResource::DebugSession(1)), "x"),
    );
    assert!(r.contains("does not own"), "{r}");

    // A route the charter does not name revokes the session.
    let other_model = CallContext::new(
        Caller::Agent {
            run: RUN,
            provider: "p".into(),
            model: "bigger".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    )
    .in_agent_session(mine)
    .with_route_endpoint("http://127.0.0.1:9/v1");
    assert!(f.ide.agent_call(&other_model, read, "read").is_err());
    assert!(f.ide.agent_session(mine.session).unwrap().state.is_closed());
    // So does the host reporting a new endpoint for a run.
    f.ide.agent_route_changed(
        RUN + 1,
        &RouteBinding {
            endpoint: "http://127.0.0.1:10/v1".into(),
            ..route()
        },
    );
    assert!(
        f.ide
            .agent_session(other.session)
            .unwrap()
            .state
            .is_closed()
    );
}

#[test]
fn commands_reach_agents_only_through_their_descriptor_and_ownership() {
    let mut f = fixture(true);
    let binding = approve(&mut f.ide, RUN, route(), ALL);
    let cx = in_session(RUN, binding);

    // Descriptors: built-in, debugger classes only, never presentational.
    for (id, op) in AGENT_OPERATIONS {
        let command = f.ide.commands().get(id).expect("registered");
        assert_eq!(command.meta.agent, Some(*op), "{id}");
        assert!(id.starts_with("debug."), "{id}");
        assert!(matches!(
            op.class,
            OperationClass::DebugExecution | OperationClass::DebugTerminate
        ));
    }
    let with: Vec<String> = f
        .ide
        .commands()
        .iter()
        .filter(|c| c.meta.agent.is_some())
        .map(|c| c.id.clone())
        .collect();
    assert_eq!(with.len(), AGENT_OPERATIONS.len());

    // Every command: with a descriptor, refused for ownership (no session
    // the agent owns is focused); without one, an agent cannot run it.
    let ids: Vec<String> = f.ide.commands().iter().map(|c| c.id.clone()).collect();
    for id in &ids {
        let err = f.ide.execute_command_as(&cx, id, None).unwrap_err();
        if with.contains(id) {
            assert!(err.contains("does not own"), "{id}: {err}");
        } else {
            assert!(
                err.contains("cannot run commands")
                    || err.contains("tasks run only through the charter")
                    || err.contains("the session is"),
                "{id}: {err}"
            );
        }
        if f.ide
            .agent_session(binding.session)
            .unwrap()
            .state
            .is_closed()
        {
            break;
        }
    }
    // An extension cannot register an agent operation.
    let mut registry = ide_core::commands::CommandRegistry::default();
    let meta = ide_core::commands::CommandMeta {
        agent: Some(AGENT_OPERATIONS[0].1),
        ..Default::default()
    };
    let refused = registry.register(ide_core::commands::CommandDescriptor {
        id: "acme.tool/pause".into(),
        title: "Pause".into(),
        shortcut: None,
        source: ide_core::commands::CommandSource::Extension("acme.tool".into()),
        handler: ide_core::commands::CommandHandler::Declarative(
            ide_extensions::CommandAction::InsertText("x".into()),
        ),
        meta,
    });
    assert!(refused.is_err());
}

#[test]
fn every_agent_tool_in_a_session_goes_through_the_charter() {
    let mut f = fixture(true);
    let mut tools = AgentTools::new("p/m");
    let mut binding = approve(&mut f.ide, tools.run(), route(), ALL);
    tools.bind_agent_session(Some(binding));
    tools.set_endpoint(&route().endpoint);
    let registry = f.ide.tool_registry();
    let defs: Vec<_> = registry.tools().to_vec();
    assert!(defs.len() >= 10);
    for (i, def) in defs.iter().enumerate() {
        // The refusals below are a flood (more than ten a minute): the
        // session drains, and the rest go to a fresh one.
        let state = f.ide.agent_session(binding.session).unwrap().state;
        if state != ide_core::agent_sessions::AgentSessionState::Active {
            assert!(
                matches!(
                    state,
                    ide_core::agent_sessions::AgentSessionState::Draining(
                        ide_core::agent_sessions::EndReason::RefusalFlood
                    )
                ),
                "{state:?}"
            );
            f.ide.agent_cleanup_at(std::time::Instant::now());
            binding = approve(&mut f.ide, tools.run(), route(), ALL);
            tools.bind_agent_session(Some(binding));
        }
        let before = f.ide.agent_session(binding.session).unwrap().audit.len();
        // The agent's debugging tools parse their arguments before they
        // act: give them well-formed ones naming nothing that exists.
        let args = match def.id.as_str() {
            "sorite.debug_launch" => serde_json::json!({ "configuration": "none" }),
            "sorite.debug_set_breakpoint" => {
                serde_json::json!({ "path": "src/lib.rs", "line": 1 })
            }
            "sorite.debug_remove_breakpoint" => serde_json::json!({ "id": 999 }),
            "sorite.debug_control" => {
                serde_json::json!({ "session": 999, "action": "pause", "thread": 1 })
            }
            "sorite.debug_read" => serde_json::json!({ "session": 999, "what": "threads" }),
            "sorite.debug_terminate" => serde_json::json!({ "session": 999 }),
            "sorite.debug_predict" => serde_json::json!({ "session": 999, "stop": 1 }),
            "sorite.debug_compare" => {
                serde_json::json!({ "session": 999, "predicted": 1, "stop": 1 })
            }
            "sorite.diagnose" => serde_json::json!({ "claims": [{ "claim": "x" }] }),
            "sorite.propose_fix" => serde_json::json!({ "diagnosis": 999, "explanation": "x" }),
            "sorite.tests_run" => serde_json::json!({ "project": "none" }),
            "sorite.tests_results" | "sorite.tests_cancel" => serde_json::json!({ "run": 999 }),
            "sorite.profile_run" => serde_json::json!({ "configuration": "none", "seconds": 5 }),
            "sorite.profile_read" | "sorite.profile_stop" => {
                serde_json::json!({ "capture": 999 })
            }
            "sorite.artifact_inspect" => serde_json::json!({ "configuration": "none" }),
            "sorite.artifact_listing" => {
                serde_json::json!({ "configuration": "none", "path": "lib.rs", "kind": "mir" })
            }
            "sorite.artifact_read" => serde_json::json!({ "artifact": 999 }),
            "sorite.propose_commit" => {
                serde_json::json!({ "paths": ["none.txt"], "message": "m" })
            }
            "sorite.commit_proposal_state" => serde_json::json!({ "proposal": 999 }),
            "sorite.http_send" => serde_json::json!({ "file": "none.http", "request": "0" }),
            "sorite.http_approval" => serde_json::json!({ "approval": 999 }),
            "sorite.http_result" => serde_json::json!({ "exchange": 999 }),
            "sorite.build_run" => serde_json::json!({ "configuration": "none" }),
            "sorite.build_approval" => serde_json::json!({ "approval": 999 }),
            "sorite.build_result" => serde_json::json!({ "build": 999 }),
            _ => serde_json::json!({}),
        };
        let input = ide_ai::tools::ToolInput::new(&def.id, args, String::new(), Vec::new());
        let result = {
            let mut s = ToolSession {
                ide: &mut f.ide,
                tools: &mut tools,
            };
            ide_ai::tools::ToolHost::start_tool(&mut s, i as u64 + 1, &input, &def.limits, None)
        };
        let audit = &f.ide.agent_session(binding.session).unwrap().audit;
        let after = audit.len()
            - audit[before..]
                .iter()
                .filter(|r| r.operation == "transition")
                .count();
        assert_eq!(
            after,
            before + 1,
            "{} was not accounted in the session: {:?}",
            def.id,
            &f.ide.agent_session(binding.session).unwrap().audit[before..]
        );
        match def.id.as_str() {
            "sorite.run_task" => {
                let err = result.unwrap_err();
                assert!(
                    err.message.contains("tasks run only through the charter"),
                    "{err:?}"
                );
            }
            // The debugging tools act only on what the session owns:
            // refused with a reason naming that, accounted all the same.
            id if ide_core::agent_debug_tools::is_agent_tool(id) => {}
            // The rest are reads and proposals: whatever their handler
            // says about the empty arguments, the charter admitted them.
            _ => {
                if let Err(err) = &result {
                    assert!(
                        !err.message.contains("charter") && !err.message.contains("agent session"),
                        "{}: {err:?}",
                        def.id
                    );
                }
            }
        }
    }
    // Queries through the capability registry carry the same context.
    let cx = in_session(tools.run(), binding);
    let before = f.ide.agent_session(binding.session).unwrap().audit.len();
    let _ = f
        .ide
        .call_capability(&cx, "sorite.toolchain_snapshot", serde_json::json!({}));
    assert_eq!(
        f.ide.agent_session(binding.session).unwrap().audit.len(),
        before + 1
    );

    // External tools are refused in a session, before any adapter.
    let mut external = ide_core::ai_session::AiSession::new(std::sync::Arc::new(|| {}));
    let err = external
        .call_external_tool(&f.ide, &cx, "none", "t", serde_json::json!({}))
        .unwrap_err();
    assert!(
        err.message.contains("not available in an agent session"),
        "{err:?}"
    );
}

#[test]
fn outside_a_session_run_task_keeps_its_per_run_approval() {
    let mut f = fixture(true);
    let mut tools = AgentTools::new("p/m");
    let registry = f.ide.tool_registry();
    let def = registry.by_id("sorite.run_task").unwrap().clone();
    let input = ide_ai::tools::ToolInput::new(
        "sorite.run_task",
        serde_json::json!({"task_id": "none"}),
        String::new(),
        Vec::new(),
    );
    let mut s = ToolSession {
        ide: &mut f.ide,
        tools: &mut tools,
    };
    let err =
        ide_ai::tools::ToolHost::start_tool(&mut s, 1, &input, &def.limits, None).unwrap_err();
    assert!(
        err.message.contains("after the user approves it"),
        "{err:?}"
    );
}

#[test]
fn effective_fingerprints_follow_what_would_actually_run() {
    let mut f = fixture(true);
    let binding = approve(&mut f.ide, RUN, route(), ALL);
    let id = binding.session;
    for config in ["api", "web", "both"] {
        f.ide.agent_configuration_current(id, config).unwrap();
    }

    // A platform override (an inherited setting) for this platform.
    let mut web = f.ide.run_configuration("web").unwrap().config.clone();
    web.platform.insert(
        ide_core::runconfig::current_platform().to_owned(),
        PlatformOverride {
            program: Some("pnpm".into()),
            ..PlatformOverride::default()
        },
    );
    f.ide
        .save_run_configuration(web, Scope::Shared, Some("web"))
        .unwrap();
    // Revalidation before execution catches it even before the next turn.
    assert!(f.ide.agent_configuration_current(id, "web").is_err());
    // The compound that starts `web` drifted with it.
    f.ide.poll(Instant::now());
    let names: Vec<String> = f
        .ide
        .agent_session(id)
        .unwrap()
        .charter
        .configurations()
        .iter()
        .map(|c| c.id.clone())
        .collect();
    assert_eq!(names, ["api"]);
    assert!(f.ide.agent_configuration_current(id, "both").is_err());
    f.ide.agent_configuration_current(id, "api").unwrap();

    // A compound component changed, with the compound itself untouched.
    let binding = approve(&mut f.ide, RUN + 1, route(), ALL);
    let mut api = f.ide.run_configuration("api").unwrap().config.clone();
    api.args.push("--no-build".into());
    f.ide
        .save_run_configuration(api, Scope::Shared, Some("api"))
        .unwrap();
    assert!(
        f.ide
            .agent_configuration_current(binding.session, "both")
            .is_err()
    );

    // The folder's execution target changed between approval and
    // execution (no configuration file changed).
    let binding = approve(&mut f.ide, RUN + 2, route(), ALL);
    f.ide
        .agent_configuration_current(binding.session, "api")
        .unwrap();
    let root = f.ide.roots()[0].id();
    let _target = ide_core::testing::TestTarget::attach(&mut f.ide, root, "box");
    let err = f
        .ide
        .agent_configuration_current(binding.session, "api")
        .unwrap_err();
    assert!(err.to_string().contains("changed since"), "{err}");
    assert!(
        f.ide
            .agent_session(binding.session)
            .unwrap()
            .charter
            .configurations()
            .iter()
            .all(|c| c.id != "api")
    );

    // A configuration the charter never named.
    assert!(
        f.ide
            .agent_configuration_current(binding.session, "nope")
            .is_err()
    );
}

/// The resolved toolchain is part of the fingerprint: a newer runtime
/// appearing between approval and execution invalidates the entry.
#[cfg(unix)]
#[test]
fn a_toolchain_resolving_differently_invalidates_the_entry() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let machine = base.join("machine");
    let home = machine.join("home");
    let node = |version: &str| {
        let bin = home.join(format!(".nvm/versions/node/v{version}/bin/node"));
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(&bin, "#!/bin/sh\necho v0\n").unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    };
    node("22.4.0");
    let empty = machine.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let mut env = std::collections::BTreeMap::new();
    env.insert("PATH".to_owned(), empty.to_string_lossy().into_owned());
    let mut host = ide_toolchains::Host::new(
        ide_toolchains::Os::current(),
        ide_toolchains::Arch::current(),
        Some(home.clone()),
        env,
    );
    host.system_root = Some(machine.clone());
    let root = base.join("work");
    fs::create_dir_all(root.join(".sorite")).unwrap();
    fs::write(
        root.join(".sorite/run.toml"),
        "version = 1\n\n[[configuration]]\nid = \"app\"\nname = \"App\"\ntype = \"custom\"\nprogram = \"node\"\nargs = [\"app.js\"]\ntoolchain = \"node\"\n",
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
    options.toolchain_host = Some(host);
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    ide.toolchains_activate_all();
    let settle = |ide: &mut Ide| {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            ide.poll(Instant::now());
            ide.wait_for_background(Duration::from_millis(20));
            if ide.run_configuration("app").is_some() && !ide.toolchains_discovering() {
                break;
            }
            assert!(Instant::now() < deadline, "never settled");
        }
    };
    settle(&mut ide);
    let first = ide.effective_configuration_fingerprint("app").unwrap();
    let request = CharterRequest {
        roots: vec![ide_contracts::wire::RootId(ide.roots()[0].id().0)],
        configurations: vec!["app".into()],
        tests: Vec::new(),
        classes: vec!["debug.launch".into()],
        budgets: None,
        purpose: String::new(),
    };
    let draft = ide.agent_charter_draft(RUN, route(), &request).unwrap();
    let session = ide.approve_agent_charter(draft).unwrap();
    ide.agent_configuration_current(session, "app").unwrap();

    node("23.1.0");
    let version = ide.toolchains_version();
    ide.toolchains_rediscover();
    let deadline = Instant::now() + Duration::from_secs(20);
    while ide.toolchains_version() == version || ide.toolchains_discovering() {
        assert!(Instant::now() < deadline, "rediscovery never finished");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
    let second = ide.effective_configuration_fingerprint("app").unwrap();
    assert_ne!(
        first, second,
        "the newer node did not change the resolution"
    );
    assert!(ide.agent_configuration_current(session, "app").is_err());
}

#[test]
fn with_ai_off_agent_calls_create_nothing() {
    let mut f = fixture(false);
    let file = f.root.join("src/lib.rs");
    let read = Request::new(AccessClass::Query(Sensitivity::Content)).at(&file);
    // Outside a session: today's rule, and no agent session state.
    f.ide.check(&outside(RUN), read).unwrap();
    let forged = in_session(
        RUN,
        AgentBinding {
            session: ide_contracts::wire::AgentSessionId(1),
            generation: 1,
        },
    );
    assert!(f.ide.agent_call(&forged, read, "read").is_err());
    assert!(!f.ide.agent_sessions_created());
}

#[test]
fn a_session_reads_only_the_folders_its_charter_names() {
    let mut f = fixture(true);
    let second = f._dir.path().join("second");
    fs::create_dir_all(&second).unwrap();
    fs::write(second.join("notes.txt"), "private\n").unwrap();
    let second = ide_core::workspace::canonicalize(&second).unwrap();
    f.ide.add_roots(vec![second.clone()]).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while f.ide.roots().len() < 2 {
        assert!(Instant::now() < deadline, "the folder never opened");
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(20));
    }
    let second_id = f.ide.roots()[1].id();
    f.ide
        .set_root_permission(
            second_id,
            ide_core::trust::Permission::ExternalSharing,
            true,
        )
        .unwrap();
    // The charter names the first folder only.
    let request = CharterRequest {
        roots: vec![ide_contracts::wire::RootId(f.ide.roots()[0].id().0)],
        configurations: Vec::new(),
        tests: Vec::new(),
        classes: Vec::new(),
        budgets: None,
        purpose: String::new(),
    };
    let draft = f.ide.agent_charter_draft(RUN, route(), &request).unwrap();
    let session = f.ide.approve_agent_charter(draft).unwrap();
    let cx = in_session(
        RUN,
        AgentBinding {
            session,
            generation: 1,
        },
    );
    let inside = f.root.join("src/lib.rs");
    let outside_charter = second.join("notes.txt");
    f.ide
        .agent_call(
            &cx,
            Request::new(AccessClass::Query(Sensitivity::Content)).at(&inside),
            "read",
        )
        .unwrap();
    // The same agent outside a session may read the second folder.
    f.ide
        .check(
            &outside(RUN + 9),
            Request::new(AccessClass::Query(Sensitivity::Content)).at(&outside_charter),
        )
        .unwrap();
    let r = reason(f.ide.agent_call(
        &cx,
        Request::new(AccessClass::Query(Sensitivity::Content)).at(&outside_charter),
        "read",
    ));
    assert!(
        r.contains("outside the folders of the agent session's charter"),
        "{r}"
    );
}

#[test]
fn every_call_is_checked_against_the_charters_endpoint() {
    // AG-011 review F7: the endpoint the host attached to the call is
    // compared with the charter on every call, not copied from it.
    let mut f = fixture(true);
    let file = f.root.join("src/lib.rs");
    let read = Request::new(AccessClass::Query(Sensitivity::Content)).at(&file);
    let mine = approve(&mut f.ide, RUN, route(), ALL);
    f.ide
        .agent_call(&in_session(RUN, mine), read, "read")
        .unwrap();

    let elsewhere = CallContext::new(agent(RUN), CancelToken::new(), Deadline::NONE)
        .in_agent_session(mine)
        .with_route_endpoint("http://127.0.0.1:10/v1");
    assert!(f.ide.agent_call(&elsewhere, read, "read").is_err());
    let state = f.ide.agent_session(mine.session).unwrap().state;
    assert!(state.is_closed(), "{state:?}");

    // A call without an endpoint never matches a charter that names one.
    let other = approve(&mut f.ide, RUN + 1, route(), ALL);
    let unnamed = CallContext::new(agent(RUN + 1), CancelToken::new(), Deadline::NONE)
        .in_agent_session(other);
    assert!(f.ide.agent_call(&unnamed, read, "read").is_err());
    assert!(
        f.ide
            .agent_session(other.session)
            .unwrap()
            .state
            .is_closed()
    );
}
