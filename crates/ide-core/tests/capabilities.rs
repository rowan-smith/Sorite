//! PF-009: the capability registry (ADR 0051). The tool list is the
//! registry (snapshot oracle), registration rules, the access matrix,
//! per-caller limits under a flood (I-10), stale results (I-9),
//! cancellation, deadlines, bounded output, counters and a synthetic
//! second registrant.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ide_contracts::{CapabilityDescriptor, ContractId, ExtensionId, Origin};
use ide_core::access::{
    AccessClass, CallContext, Caller, CancelToken, Deadline, Request, Sensitivity,
};
use ide_core::ai::host::{AiHost, ContextRequest};
use ide_core::ai::tools::{
    ExecutionPlan, ToolErrorKind, ToolInput, ToolLimits, ToolOutput, ToolStart, validate,
};
use ide_core::ai_tools::ToolSession;
use ide_core::capabilities::{
    CallTicket, CallerLimits, Capability, CapabilityHandler, CapabilityRegisterError, CostHints,
    NativeCapability, budget,
};
use ide_core::config::ConfigPaths;
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};
use serde_json::{Value, json};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn fixture(trusted: bool, sharing: bool) -> Fixture {
    fixture_with("", trusted, sharing)
}

fn fixture_with(settings: &str, trusted: bool, sharing: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
    fs::create_dir_all(base.join("config")).unwrap();
    fs::write(base.join("config/settings.toml"), settings).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(trusted).unwrap();
    ide.set_workspace_sharing(sharing).unwrap();
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn cx(caller: Caller) -> CallContext {
    CallContext::new(caller, CancelToken::new(), Deadline::NONE)
}

fn extension() -> Caller {
    Caller::Extension(ide_core::access::InstallId::new(
        "local-1",
        ExtensionId::parse("acme.tool").unwrap(),
    ))
}

fn agent() -> Caller {
    Caller::Agent {
        run: 99,
        provider: "p".into(),
        model: "m".into(),
    }
}

/// Wait for a call's result, polling the session as a host would.
fn wait(ide: &mut Ide, ticket: CallTicket) -> Result<ToolOutput, ide_core::ai::tools::ToolError> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(result) = ide.poll_capability(ticket) {
            return result;
        }
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
        assert!(Instant::now() < deadline, "timed out");
    }
}

// ---- a synthetic second registrant ---------------------------------------------------

static RELEASE: AtomicBool = AtomicBool::new(false);
static CANCELLED: AtomicBool = AtomicBool::new(false);
/// Tests that drive RELEASE and CANCELLED run one at a time: test threads
/// share them, and one test resetting RELEASE while another waits for its
/// late results left that one waiting until it timed out (macOS CI
/// 49769656209).
static SLOW_TOOLS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn slow_tools() -> std::sync::MutexGuard<'static, ()> {
    SLOW_TOOLS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn start_slow(
    s: &mut ToolSession<'_>,
    call: u64,
    _: &ToolInput,
    _: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ide_core::ai::tools::ToolError> {
    s.pend(call, |_, _| {
        RELEASE.load(Ordering::SeqCst).then(|| {
            Ok(ToolOutput {
                content: "late".into(),
                items: 1,
                ..ToolOutput::default()
            })
        })
    });
    Ok(ToolStart::Pending)
}

fn start_huge(
    _: &mut ToolSession<'_>,
    _: u64,
    _: &ToolInput,
    _: &ToolLimits,
    _: Option<&ExecutionPlan>,
) -> Result<ToolStart, ide_core::ai::tools::ToolError> {
    Ok(ToolStart::Done(ToolOutput {
        content: "x".repeat(1024 * 1024),
        items: 1,
        ..ToolOutput::default()
    }))
}

fn synthetic(
    id: &str,
    origin: Origin,
    start: ide_core::capabilities::StartFn,
    time: Duration,
) -> Capability {
    Capability {
        descriptor: CapabilityDescriptor {
            id: id.into(),
            version: 1,
            contract: ContractId::parse("sorite.capability.query").unwrap(),
            description: "A synthetic query.".into(),
            output: "text.".into(),
            input_schema: json!({"type": "object", "properties": {"path": {"type": "string"}}, "additionalProperties": false}),
            class: AccessClass::Query(Sensitivity::Structure),
            cost: CostHints {
                may_block: true,
                expected_bytes: 16,
            },
            limits: budget(1024, 1024, 10, time),
            origin,
            tool: false,
            context: None,
        },
        handler: CapabilityHandler::Native(NativeCapability::Query {
            owner: "tests",
            validate: validate::optional_path,
            start,
        }),
    }
}

fn acme() -> Origin {
    Origin::Extension {
        id: ExtensionId::parse("acme.tool").unwrap(),
    }
}

// ---- tests ----------------------------------------------------------------------------

/// The tool list sent to providers is generated from the registry and is
/// exactly the reviewed fixture (written from the code before PF-009; P4-033
/// added the index tools). `UPDATE_TOOL_SPECS=1` rewrites it after a
/// deliberate change.
#[test]
fn generated_tool_specifications_are_unchanged() {
    let f = fixture(true, true);
    let specs: Vec<Value> = f
        .ide
        .ai_tools()
        .iter()
        .map(|t| {
            let s = t.spec();
            json!({"name": s.name, "description": s.description, "input_schema": s.input_schema,
              "access": t.access.label(), "max_input_bytes": t.limits.max_input_bytes,
              "max_output_bytes": t.limits.max_output_bytes, "max_items": t.limits.max_items,
              "timeout_secs": t.limits.timeout.as_secs()})
        })
        .collect();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tool-specs.json");
    if std::env::var_os("UPDATE_TOOL_SPECS").is_some() {
        let text = serde_json::to_string_pretty(&Value::Array(specs.clone())).unwrap();
        fs::write(&path, text + "\n").unwrap();
    }
    let expected: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(Value::Array(specs), expected);
}

#[test]
fn no_tool_runs_commands_or_controls_the_debugger() {
    let f = fixture(true, true);
    for def in f.ide.ai_tools() {
        for word in [
            "shell",
            "exec",
            "command",
            "argv",
            "env",
            "install",
            "commit",
            "push",
            "publish",
            "evaluate",
            "step",
            "pause",
            "resume",
            "breakpoint",
            "set_variable",
        ] {
            assert!(!def.id.contains(word), "{} looks like `{word}`", def.id);
        }
    }
    // Queries and context sources are never offered as tools.
    let ids: Vec<String> = f.ide.ai_tools().into_iter().map(|t| t.id).collect();
    assert_eq!(ids.len(), 16);
    let queries = [
        "sorite.workspace_symbols",
        "sorite.vcs_status",
        "sorite.vcs_diff",
        "sorite.toolchain_snapshot",
    ];
    assert!(ids.iter().all(|id| id.starts_with("sorite.")
        && !id.starts_with("sorite.context.")
        && !queries.contains(&id.as_str())));
}

/// A description that sends a model to a tool it does not have costs it a
/// refused call (P4H-019: `sorite.outline` was named and not offered).
#[test]
fn descriptions_name_only_tools_that_are_offered() {
    let f = fixture(true, true);
    let tools = f.ide.ai_tools();
    let ids: Vec<&str> = tools.iter().map(|t| t.id.as_str()).collect();
    for tool in &tools {
        for (at, _) in tool.description.match_indices("sorite.") {
            let name: String = tool.description[at..]
                .chars()
                .take_while(|c| c.is_ascii_lowercase() || matches!(c, '_' | '.'))
                .collect();
            let name = name.trim_end_matches('.');
            assert!(ids.contains(&name), "{} names {name}", tool.id);
        }
    }
}

#[test]
fn registration_refuses_duplicates_bad_ids_foreign_handlers_and_bad_roles() {
    let mut f = fixture(true, true);
    let slow = |id: &str| synthetic(id, acme(), start_slow, Duration::from_secs(5));
    assert!(f.ide.register_capability(slow("acme.slow")).is_ok());
    match f.ide.register_capability(Capability {
        descriptor: CapabilityDescriptor {
            origin: Origin::BuiltIn,
            ..slow("acme.slow").descriptor
        },
        ..slow("acme.slow")
    }) {
        Err(CapabilityRegisterError::Duplicate { existing, new, .. }) => {
            assert_eq!(existing, "extension acme.tool");
            assert_eq!(new, "built-in");
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        f.ide.register_capability(slow("Not An Id")),
        Err(CapabilityRegisterError::InvalidId { .. })
    ));
    for handler in [
        CapabilityHandler::Declarative,
        CapabilityHandler::Frontend,
        CapabilityHandler::Endpoint,
    ] {
        let refused = f.ide.register_capability(Capability {
            handler,
            ..slow("acme.remote")
        });
        assert!(
            matches!(
                refused,
                Err(CapabilityRegisterError::HandlerNotAllowed { .. })
            ),
            "{refused:?}"
        );
    }
    let mut proposal = slow("acme.propose");
    proposal.descriptor.class = AccessClass::Proposal;
    assert!(matches!(
        f.ide.register_capability(proposal),
        Err(CapabilityRegisterError::Inconsistent { .. })
    ));
    let mut context = slow("acme.context");
    context.descriptor.context = Some(ide_core::capabilities::ContextRole { priority: 0 });
    assert!(matches!(
        f.ide.register_capability(context),
        Err(CapabilityRegisterError::Inconsistent { .. })
    ));
    // Unregistering removes the entry from every view.
    assert!(f.ide.unregister_capability("acme.slow").is_some());
    assert!(f.ide.capability_registry().get("acme.slow").is_none());
}

/// Each registered query, for each caller: allowed exactly when the one
/// access check allows its registered class; proposal and privileged
/// entries are never callable as plain queries.
#[test]
fn access_matrix_follows_the_registered_class() {
    for (trusted, sharing) in [(true, true), (false, false), (true, false)] {
        let mut f = fixture(trusted, sharing);
        let entries: Vec<(String, AccessClass, bool)> = f
            .ide
            .capability_registry()
            .list(&Default::default())
            .into_iter()
            .filter(|d| d.context.is_none())
            .map(|d| (d.id.clone(), d.class, d.tool))
            .collect();
        for caller in [Caller::User, extension(), agent()] {
            for (id, class, _) in &entries {
                let allowed = f
                    .ide
                    .check(&cx(caller.clone()), Request::new(*class))
                    .is_ok();
                let result = f
                    .ide
                    .call_capability(&cx(caller.clone()), id, valid_args(id));
                let denied = matches!(&result, Err(e) if e.kind == ToolErrorKind::Denied);
                if !matches!(class, AccessClass::Query(_)) {
                    assert!(denied, "{id} is not a query");
                } else if !allowed {
                    assert!(
                        denied,
                        "{id} as {caller:?} (trusted {trusted}, sharing {sharing})"
                    );
                } else {
                    // Allowed: whatever the handler says, never a denial
                    // from the access check (arguments may be invalid).
                    assert!(
                        !matches!(&result, Err(e) if e.kind == ToolErrorKind::Denied && e.message.contains("not callable")),
                        "{id}"
                    );
                }
                if let Ok(ticket) = result {
                    f.ide.cancel_capability(ticket);
                }
            }
        }
    }
}

/// Arguments each built-in entry accepts.
fn valid_args(id: &str) -> Value {
    match id {
        "sorite.read_range" => json!({"path": "main.rs", "start_line": 1, "end_line": 1}),
        "sorite.search_text" => json!({"query": "main"}),
        "sorite.definitions" | "sorite.references" => {
            json!({"path": "main.rs", "line": 1, "column": 1})
        }
        "sorite.outline" | "sorite.vcs_diff" | "sorite.open_for_analysis" => {
            json!({"path": "main.rs"})
        }
        "sorite.workspace_symbols" | "sorite.indexed_symbols" => json!({"query": "m"}),
        _ => json!({}),
    }
}

#[test]
fn queries_answer_through_the_registry() {
    let mut f = fixture(true, true);
    let ticket = f
        .ide
        .call_capability(&cx(Caller::User), "sorite.toolchain_snapshot", json!({}))
        .unwrap();
    assert!(wait(&mut f.ide, ticket).is_ok());
    let ticket = f
        .ide
        .call_capability(&cx(Caller::User), "sorite.vcs_status", json!({}))
        .unwrap();
    let status = wait(&mut f.ide, ticket).unwrap();
    assert!(
        status.content.contains("No version-control repository"),
        "{}",
        status.content
    );
    let ticket = f
        .ide
        .call_capability(&cx(Caller::User), "sorite.list_files", json!({}))
        .unwrap();
    let listing = wait(&mut f.ide, ticket).unwrap();
    assert!(listing.content.contains("main.rs"), "{}", listing.content);
    // Unknown ids and invalid arguments are typed errors.
    let unknown = f
        .ide
        .call_capability(&cx(Caller::User), "acme.nothing", json!({}));
    assert_eq!(unknown.unwrap_err().kind, ToolErrorKind::UnknownTool);
    let invalid = f
        .ide
        .call_capability(&cx(Caller::User), "sorite.list_files", json!({"x": 1}));
    assert_eq!(invalid.unwrap_err().kind, ToolErrorKind::InvalidInput);
}

/// I-10: a background caller flooding the registry is held to its limits;
/// the person is not.
#[test]
fn a_flood_from_a_background_caller_is_limited_and_the_person_is_not() {
    let _serial = slow_tools();
    let mut f = fixture(true, true);
    f.ide.set_capability_caller_limits(CallerLimits {
        max_in_flight: 4,
        max_per_minute: 50,
    });
    f.ide
        .register_capability(synthetic(
            "acme.slow",
            acme(),
            start_slow,
            Duration::from_secs(30),
        ))
        .unwrap();
    RELEASE.store(false, Ordering::SeqCst);
    let ext = cx(agent());
    let mut tickets = Vec::new();
    let mut limited = 0;
    for _ in 0..10 {
        match f.ide.call_capability(&ext, "acme.slow", json!({})) {
            Ok(t) => tickets.push(t),
            Err(e) => {
                assert_eq!(e.kind, ToolErrorKind::Limit);
                limited += 1;
            }
        }
    }
    assert_eq!(tickets.len(), 4, "at most four in flight");
    assert_eq!(limited, 6);
    // Calls per minute: fast calls are counted too.
    let mut ok = 0;
    for _ in 0..200 {
        if f.ide
            .call_capability(&ext, "sorite.toolchain_snapshot", json!({}))
            .is_ok()
        {
            ok += 1;
        }
    }
    assert!(ok <= 50 - 4, "{ok} calls admitted past the rate limit");
    // The person meanwhile is served at once, without limits.
    let started = Instant::now();
    for _ in 0..200 {
        let t = f
            .ide
            .call_capability(&cx(Caller::User), "sorite.toolchain_snapshot", json!({}))
            .unwrap();
        assert!(f.ide.poll_capability(t).unwrap().is_ok());
    }
    eprintln!("200 user calls during the flood: {:?}", started.elapsed());
    // Finishing the background calls frees their slots.
    RELEASE.store(true, Ordering::SeqCst);
    for t in tickets {
        assert_eq!(wait(&mut f.ide, t).unwrap().content, "late");
    }
    let counters = f.ide.capability_registry().caller_counters();
    let ext_counters = counters.iter().find(|(k, _)| k == "agent:99").unwrap().1;
    assert!(ext_counters.calls >= 4 + ok);
    assert!(ext_counters.failures >= 6, "limit refusals are counted");
    RELEASE.store(false, Ordering::SeqCst);
}

/// I-9: a result computed for an older revision is dropped as stale.
#[test]
fn a_late_result_for_an_older_revision_is_stale() {
    let _serial = slow_tools();
    let mut f = fixture(true, true);
    f.ide
        .register_capability(synthetic(
            "acme.slow_doc",
            acme(),
            start_slow,
            Duration::from_secs(30),
        ))
        .unwrap();
    let doc = f.ide.open_file(&f.root.join("main.rs")).unwrap();
    RELEASE.store(false, Ordering::SeqCst);
    let ticket = f
        .ide
        .call_capability(
            &cx(Caller::User),
            "acme.slow_doc",
            json!({"path": "main.rs"}),
        )
        .unwrap();
    assert!(f.ide.poll_capability(ticket).is_none());
    f.ide.edit(doc, EditCommand::Insert("// x\n".into()));
    RELEASE.store(true, Ordering::SeqCst);
    let err = wait(&mut f.ide, ticket).unwrap_err();
    assert_eq!(err.kind, ToolErrorKind::Stale, "{err:?}");
    RELEASE.store(false, Ordering::SeqCst);
}

#[test]
fn cancelling_or_passing_the_deadline_ends_a_call_mid_way() {
    let _serial = slow_tools();
    let mut f = fixture(true, true);
    f.ide
        .register_capability(synthetic(
            "acme.slow_c",
            acme(),
            start_slow,
            Duration::from_millis(50),
        ))
        .unwrap();
    RELEASE.store(false, Ordering::SeqCst);
    CANCELLED.store(false, Ordering::SeqCst);
    let token = CancelToken::new();
    let caller = CallContext::new(Caller::User, token.clone(), Deadline::NONE);
    let ticket = f
        .ide
        .call_capability(&caller, "acme.slow_c", json!({}))
        .unwrap();
    assert!(f.ide.poll_capability(ticket).is_none());
    token.cancel();
    assert_eq!(
        f.ide.poll_capability(ticket).unwrap().unwrap_err().kind,
        ToolErrorKind::Cancelled
    );
    assert!(f.ide.poll_capability(ticket).is_none(), "reported once");
    assert_eq!(f.ide.capabilities_in_flight(), 0);
    // The entry's time limit (50 ms) bounds the call.
    let ticket = f
        .ide
        .call_capability(&cx(Caller::User), "acme.slow_c", json!({}))
        .unwrap();
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(
        f.ide.poll_capability(ticket).unwrap().unwrap_err().kind,
        ToolErrorKind::Limit
    );
    // Unregistering ends calls in flight as unavailable.
    let ticket = f
        .ide
        .call_capability(&cx(Caller::User), "acme.slow_c", json!({}))
        .unwrap();
    f.ide.unregister_capability("acme.slow_c");
    assert_eq!(
        f.ide.poll_capability(ticket).unwrap().unwrap_err().kind,
        ToolErrorKind::Unavailable
    );
}

#[test]
fn an_oversized_result_is_cut_and_marked() {
    let mut f = fixture(true, true);
    f.ide
        .register_capability(synthetic(
            "acme.huge",
            acme(),
            start_huge,
            Duration::from_secs(5),
        ))
        .unwrap();
    let ticket = f
        .ide
        .call_capability(&cx(Caller::User), "acme.huge", json!({}))
        .unwrap();
    let output = wait(&mut f.ide, ticket).unwrap();
    assert!(output.truncated);
    assert!(output.content.len() <= 1024);
    assert!(output.content.ends_with("[truncated]"));
    let origins = f.ide.capability_registry().origin_counters();
    let acme = origins
        .iter()
        .find(|(k, _)| k == "extension acme.tool")
        .unwrap()
        .1;
    assert_eq!(acme.calls, 1);
    assert!(acme.bytes <= 1024);
}

/// Context collection asks only registered sources: removing one omits
/// what it would have answered.
#[test]
fn context_comes_from_registered_sources_only() {
    let mut f = fixture(true, true);
    let doc = f.ide.open_file(&f.root.join("main.rs")).unwrap();
    let request = ContextRequest::Document {
        document: doc.as_u64(),
        around_line: Some(1),
    };
    assert!(f.ide.ai_context(&request).is_ok());
    assert_eq!(f.ide.estimate_context(&request), Some(13));
    let sources = f.ide.context_sources();
    assert_eq!(sources.len(), 25);
    assert!(sources.iter().any(|s| s.id == "sorite.context.document"));
    f.ide.unregister_capability("sorite.context.document");
    assert!(
        !f.ide
            .context_sources()
            .iter()
            .any(|s| s.id == "sorite.context.document")
    );
    let err = f.ide.ai_context(&request).unwrap_err();
    assert!(
        err.to_string().contains("no registered context source"),
        "{err}"
    );
}

/// An agent's grant is checked per call: the registry is consulted on
/// every call, so a tool unregistered mid-run is no longer callable.
#[test]
fn a_tool_unregistered_mid_run_is_refused_per_call() {
    use ide_core::ai::tools::ToolHost;
    let mut f = fixture(true, true);
    let tools = f.ide.tool_registry();
    let (def, input) = tools
        .parse(&ide_core::ai::model::ToolCall {
            id: "1".into(),
            name: "sorite__project_info__v1".into(),
            arguments: json!({}),
        })
        .unwrap();
    let limits = def.limits;
    f.ide.unregister_capability("sorite.project_info");
    let mut state = ide_core::ai_tools::AgentTools::new("p/m");
    let mut session = ToolSession {
        ide: &mut f.ide,
        tools: &mut state,
    };
    let err = session.start_tool(1, &input, &limits, None).unwrap_err();
    assert_eq!(err.kind, ToolErrorKind::Unavailable);
}

/// Nothing of a personal folder inside the open one leaves through a tool:
/// no text, no path and no name of a declaration (AW-015 review, R2).
#[test]
fn no_query_tells_anything_of_a_personal_folder() {
    let mut f = fixture_with(
        "[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodels = [\"m\"]\n",
        true,
        true,
    );
    for (path, text) in [
        ("me/.kept/hidden_word.rs", "fn hidden_word() {}\n"),
        ("me/shared.rs", "fn hidden_word_shared() {}\n"),
    ] {
        fs::create_dir_all(f.root.join(path).parent().unwrap()).unwrap();
        fs::write(f.root.join(path), text).unwrap();
    }
    f.ide.add_guidance_folder(&f.root.join("me/.kept")).unwrap();
    let mut call = |id: &str, args: Value| {
        f.ide.poll(Instant::now());
        let ticket = f.ide.call_capability(&cx(agent()), id, args)?;
        wait(&mut f.ide, ticket)
    };
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let answer = call("sorite.indexed_symbols", json!({"query": "hidden_word"}));
        if matches!(&answer, Ok(o) if o.content.contains("hidden_word_shared")) {
            break;
        }
        assert!(Instant::now() < end, "the index lacks the file: {answer:?}");
        // An agent may ask only so often.
        std::thread::sleep(Duration::from_millis(500));
    }
    let personal = "me/.kept/hidden_word.rs";
    let asked = [
        ("sorite.search_text", json!({"query": "hidden_word"})),
        (
            "sorite.search_text",
            json!({"query": "hidden_word", "folder": "me/.kept"}),
        ),
        ("sorite.list_files", json!({})),
        ("sorite.list_files", json!({"folder": "me"})),
        ("sorite.list_files", json!({"folder": "me/.kept"})),
        (
            "sorite.read_range",
            json!({"path": personal, "start_line": 1, "end_line": 1}),
        ),
        ("sorite.outline", json!({"path": personal})),
        ("sorite.open_for_analysis", json!({"path": personal})),
        (
            "sorite.definitions",
            json!({"path": personal, "line": 1, "column": 5}),
        ),
        (
            "sorite.references",
            json!({"path": personal, "line": 1, "column": 5}),
        ),
        ("sorite.vcs_diff", json!({"path": personal})),
        ("sorite.indexed_symbols", json!({"query": "hidden_word"})),
        ("sorite.workspace_symbols", json!({"query": "hidden_word"})),
        ("sorite.project_info", json!({})),
        ("sorite.diagnostics", json!({})),
        ("sorite.vcs_status", json!({})),
    ];
    let mut shared = Vec::new();
    for (id, args) in asked {
        let answer = match call(id, args.clone()) {
            Ok(output) => {
                assert!(
                    !output.files.iter().any(|f| f.contains(".kept")),
                    "{id} {args}: {:?}",
                    output.files
                );
                output.content
            }
            Err(e) => e.message,
        };
        if answer.contains("hidden_word_shared") || answer.contains("me/shared.rs") {
            shared.push(id);
        }
        let rest = answer
            .replace("hidden_word_shared", "")
            .replace(personal, "");
        assert!(!rest.contains("hidden_word"), "{id} {args}: {answer}");
        // A refusal can repeat the path it was asked for, an answer not.
        if !args.to_string().contains(personal) {
            assert!(!answer.contains(personal), "{id} {args}: {answer}");
        }
    }
    // They do find the file beside it, so the silence means something.
    for id in [
        "sorite.search_text",
        "sorite.list_files",
        "sorite.indexed_symbols",
    ] {
        assert!(shared.contains(&id), "{id}: {shared:?}");
    }
}
