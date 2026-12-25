//! AW-006: the AI host's bounded set of agent runs. Limits (D6), one
//! writer per folder, read-only runs, runs linked to conversations with
//! summaries, resume as a new run without authority (W1), interruption at
//! shutdown and when AI is turned off, and the per-run revision vector.
//! Loopback model fixture only.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ide_core::ai_session::{AgentRunLimits, AgentStart, StartRefusal};
use ide_core::ai_tools::{AgentTools, ToolSession};
use ide_core::ai_workbench::ActivationCause;
use ide_core::config::ConfigPaths;
use ide_core::conversation_store::TurnKind;
use ide_core::{Ide, IdeOptions};

/// Answers every request with a one-step plan; records request bodies.
fn serve() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let bodies = Arc::clone(&seen);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut data = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&data[..end]).to_ascii_lowercase();
                    let length: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    if data.len() >= end + 4 + length {
                        bodies
                            .lock()
                            .unwrap()
                            .push(String::from_utf8_lossy(&data[end + 4..]).into_owned());
                        break;
                    }
                }
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => data.extend_from_slice(&buf[..n]),
                }
            }
            let response = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n\
                 data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"1. Look at the code\"}}]}\n\n\
                 data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
                 data: [DONE]\n\n";
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
    });
    (url, seen)
}

struct Fixture {
    _dir: tempfile::TempDir,
    roots: Vec<PathBuf>,
    ide: Ide,
    requests: Arc<Mutex<Vec<String>>>,
}

fn fixture(folders: &[&str]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let roots: Vec<PathBuf> = folders.iter().map(|f| base.join(f)).collect();
    for root in &roots {
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/lib.rs"), "pub fn one() -> i32 { 1 }\n").unwrap();
    }
    let (url, requests) = serve();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        format!(
            "[ai]\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"{url}\"\nmodels = [\"m\", \"n\"]\n\n[ai.providers.model_options.\"m\"]\ntools = true\n\n[ai.providers.model_options.\"n\"]\ntools = true\n\n[ai.routes]\nchat = \"local/m\"\nagent = \"local/m\"\n"
        ),
    )
    .unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&roots[0]).unwrap();
    if roots.len() > 1 {
        ide.add_roots(roots[1..].to_vec()).unwrap();
    }
    ide.set_workspace_trust(true).unwrap();
    ide.set_workspace_sharing(true).unwrap();
    ide.activate_ai_workbench(ActivationCause::ConversationTab)
        .unwrap();
    Fixture {
        _dir: dir,
        roots,
        ide,
        requests,
    }
}

fn start(
    f: &mut Fixture,
    objective: &str,
    writes: bool,
) -> Result<ide_ai::run::RunId, StartRefusal> {
    let start = AgentStart {
        accept_unknown_cost: true,
        writes,
        ..AgentStart::new(objective)
    };
    f.ide.with_ai(|ai, ide| ai.agent_start_run(ide, start))
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        ide.poll(Instant::now());
        thread::sleep(Duration::from_millis(5));
    }
}

fn live(ide: &Ide) -> usize {
    ide.ai().agent_runs().filter(|(_, s)| s.live()).count()
}

fn state(ide: &Ide, run: ide_ai::run::RunId) -> String {
    ide.ai()
        .agent_slot(run)
        .and_then(|s| s.agent.run.as_ref())
        .map(|r| r.state().label())
        .unwrap_or_default()
}

#[test]
fn live_runs_are_bounded_per_workspace_and_in_total() {
    let mut f = fixture(&["a"]);
    let one = start(&mut f, "look one", false).unwrap();
    let two = start(&mut f, "look two", false).unwrap();
    assert_ne!(one, two);
    let refused = start(&mut f, "look three", false).unwrap_err();
    assert!(matches!(refused, StartRefusal::Limit(_)), "{refused:?}");
    assert_eq!(live(&f.ide), 2);
    // Ending one makes room; the ended run stays listed.
    f.ide.with_ai(|ai, ide| ai.agent_end(ide, one, "done"));
    wait(&mut f.ide, "the run to end", |ide| live(ide) == 1);
    start(&mut f, "look three", false).unwrap();
    assert!(f.ide.ai().agent_slot(one).is_some());

    // Limits are clamped to the core's hard bounds.
    f.ide.ai_mut().set_agent_run_limits(AgentRunLimits {
        per_workspace: 100,
        total: 100,
    });
    assert_eq!(f.ide.ai().agent_run_limits(), AgentRunLimits::HARD);
    f.ide.ai_mut().set_agent_run_limits(AgentRunLimits {
        per_workspace: 0,
        total: 0,
    });
    assert_eq!(
        f.ide.ai().agent_run_limits(),
        AgentRunLimits {
            per_workspace: 1,
            total: 1
        }
    );
}

#[test]
fn one_run_per_folder_may_change_it_and_the_person_can_take_over() {
    let mut f = fixture(&["a"]);
    let writer = start(&mut f, "fix it", true).unwrap();
    let refused = start(&mut f, "fix it too", true).unwrap_err();
    match &refused {
        StartRefusal::Writer { run, roots, .. } => {
            assert_eq!(*run, writer);
            assert_eq!(roots, &[f.roots[0].clone()]);
        }
        other => panic!("{other:?}"),
    }
    assert!(
        refused
            .to_string()
            .contains("end it, wait for it, or take over")
    );
    // A read-only run may work beside it.
    let reader = start(&mut f, "explain it", false).unwrap();
    assert!(!f.ide.ai().agent_slot(reader).unwrap().writes);
    // Take over: end the writer, then start.
    f.ide
        .with_ai(|ai, ide| ai.agent_end(ide, writer, "taken over"));
    f.ide.with_ai(|ai, ide| ai.agent_end(ide, reader, "done"));
    wait(&mut f.ide, "both to end", |ide| live(ide) == 0);
    start(&mut f, "fix it too", true).unwrap();
}

#[test]
fn writers_in_different_folders_do_not_conflict() {
    let mut f = fixture(&["a"]);
    start(&mut f, "fix a", true).unwrap();
    // Another workspace (window) with its own folder.
    let other = f.roots[0].parent().unwrap().join("b");
    fs::create_dir_all(&other).unwrap();
    f.ide.open_workspace(&other).unwrap();
    f.ide.set_workspace_trust(true).unwrap();
    f.ide.set_workspace_sharing(true).unwrap();
    start(&mut f, "fix b", true).unwrap();
    assert_eq!(live(&f.ide), 2);
}

#[test]
fn a_read_only_run_may_look_but_not_change_anything() {
    let mut f = fixture(&["a"]);
    let mut tools = AgentTools::new("local/m");
    tools.set_read_only(true);
    let defs = f.ide.tool_registry().tools().to_vec();
    let mut refused = 0;
    for (i, def) in defs.iter().enumerate() {
        let class = f.ide.capability_class(&def.id).unwrap();
        let input = ide_ai::tools::ToolInput::new(
            &def.id,
            serde_json::json!({}),
            String::new(),
            Vec::new(),
        );
        let result = {
            let mut s = ToolSession {
                ide: &mut f.ide,
                tools: &mut tools,
            };
            ide_ai::tools::ToolHost::start_tool(&mut s, i as u64 + 1, &input, &def.limits, None)
        };
        let read_only = matches!(&result, Err(e) if e.message.contains("read-only"));
        let query = matches!(
            class,
            ide_core::access::AccessClass::Query(_) | ide_core::access::AccessClass::Event
        );
        assert_eq!(read_only, !query, "{}: {class:?}", def.id);
        refused += usize::from(read_only);
    }
    assert!(refused > 0, "some tools change the workspace");
}

#[test]
fn a_conversation_run_gets_a_summary_and_resuming_starts_a_new_run_without_authority() {
    let mut f = fixture(&["a"]);
    let conversation = f.ide.conversation_start("Tidy the parser").unwrap();
    f.ide
        .conversation_append(&conversation, TurnKind::Answer, "Start with the lexer.")
        .unwrap();
    let first = run_with_consent(&mut f, &conversation, "Do it");
    wait(&mut f.ide, "the plan", |ide| {
        state(ide, first) == "waiting for plan approval"
    });
    // The person sees the conversation excerpt in what was asked.
    let asked = f.requests.lock().unwrap().join("\n");
    assert!(
        asked.contains("Start with the lexer."),
        "history in the request"
    );
    assert!(asked.contains("it grants nothing"));
    let summary = f
        .ide
        .conversation(&conversation)
        .unwrap()
        .association
        .unwrap();
    assert_eq!(summary.roots, [f.roots[0].clone()]);

    f.ide
        .with_ai(|ai, ide| ai.agent_end(ide, first, "done for now"));
    wait(&mut f.ide, "the run to end", |ide| live(ide) == 0);
    f.ide.poll(Instant::now());
    let turns = f
        .ide
        .conversation_turns(&conversation, 0, 50)
        .unwrap()
        .turns;
    let last = turns.last().unwrap();
    assert_eq!(last.kind, TurnKind::RunSummary);
    assert!(
        last.text.contains(&format!("Agent run {}", first.0)),
        "{}",
        last.text
    );

    // Resume: a new run, no agent session (no charter) exists, and the
    // ended run stays ended.
    let second = run_with_consent(&mut f, &conversation, "Continue");
    assert_ne!(first, second);
    assert!(f.ide.agent_sessions().is_empty(), "nothing is authorised");
    assert!(!f.ide.ai().agent_slot(first).unwrap().live());
    let tools = &f.ide.ai().agent_slot(second).unwrap().agent.tools;
    assert!(tools.context().agent_session().is_none());
}

/// Run in a conversation, agreeing to its history's destination when
/// asked (the dialog's path).
fn run_with_consent(
    f: &mut Fixture,
    id: &ide_core::conversation_store::ConversationId,
    prompt: &str,
) -> ide_ai::run::RunId {
    match f.ide.conversation_run(id, prompt, true, true) {
        Ok(run) => run,
        Err(StartRefusal::History { destination, .. }) => {
            f.ide.conversation_allow_history(id, &destination).unwrap();
            f.ide.conversation_run(id, prompt, true, true).unwrap()
        }
        Err(other) => panic!("{other}"),
    }
}

/// AW-008 (W14): a conversation's history leaves only to a destination
/// the person agreed to for it; changing the model asks again, and every
/// request of a run goes to the conversation's model.
#[test]
fn history_goes_only_where_the_person_agreed_and_a_new_model_asks_again() {
    let mut f = fixture(&["a"]);
    let id = f.ide.conversation_start("Tidy the parser").unwrap();
    let asked = |f: &mut Fixture| match f.ide.conversation_run(&id, "Go on", false, true) {
        Err(StartRefusal::History { destination, turns }) => (destination, turns),
        other => panic!("expected to be asked, got {other:?}"),
    };
    let (destination, turns) = asked(&mut f);
    assert_eq!(turns, 1);
    assert!(destination.contains("model m"), "{destination}");
    assert!(f.requests.lock().unwrap().is_empty(), "nothing left before");
    assert!(
        f.ide
            .conversation_allow_history(&id, "somewhere else")
            .is_err(),
        "a stale dialog agrees to nothing"
    );
    f.ide.conversation_allow_history(&id, &destination).unwrap();
    let first = f.ide.conversation_run(&id, "Go on", false, true).unwrap();
    f.ide.with_ai(|ai, ide| ai.agent_end(ide, first, "enough"));
    wait(&mut f.ide, "the run to end", |ide| live(ide) == 0);

    // Another model: asked again, and the run uses it.
    f.ide.conversation_set_model(&id, Some("local/n")).unwrap();
    let (again, _) = asked(&mut f);
    assert!(again.contains("model n"), "{again}");
    let before = f.requests.lock().unwrap().len();
    f.ide.conversation_allow_history(&id, &again).unwrap();
    let second = f.ide.conversation_run(&id, "Go on", false, true).unwrap();
    assert!(
        f.ide
            .ai()
            .agent_slot(second)
            .unwrap()
            .agent
            .run
            .as_ref()
            .unwrap()
            .destination()
            .contains("model n")
    );
    wait(&mut f.ide, "the request", |_| {
        f.requests.lock().unwrap().len() > before
    });
    let body = f.requests.lock().unwrap().last().unwrap().clone();
    assert!(body.contains("\"model\":\"n\""), "{body}");
    // A model nobody configured is refused, nothing falls back.
    assert!(f.ide.conversation_set_model(&id, Some("local/x")).is_err());
    // Turning AI off forgets every agreement.
    f.ide.set_ai_enabled(false);
    f.ide.set_ai_enabled(true);
    f.ide
        .activate_ai_workbench(ActivationCause::ConversationTab)
        .unwrap();
    let (after, _) = asked(&mut f);
    assert_eq!(after, again, "asked again after AI was off");
}

/// AW-008: a new conversation exists from its first send, with that
/// prompt; when the run cannot start, nothing is kept.
#[test]
fn a_new_conversation_starts_with_its_first_run_or_not_at_all() {
    let mut f = fixture(&["a"]);
    let (id, run) = f
        .ide
        .conversation_new_run("Explain the parser", false, true)
        .unwrap();
    let turns = f.ide.conversation_turns(&id, 0, 10).unwrap().turns;
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].text, "Explain the parser");
    assert_eq!(
        f.ide.ai().agent_slot(run).unwrap().conversation.as_ref(),
        Some(&id)
    );
    // At the limit of live runs (2 per workspace): refused, not kept.
    start(&mut f, "another", false).unwrap();
    let count = f.ide.conversation_list(false, true).len();
    let refused = f.ide.conversation_new_run("A third", false, true);
    assert!(
        matches!(refused, Err(StartRefusal::Limit(_))),
        "{refused:?}"
    );
    assert_eq!(f.ide.conversation_list(false, true).len(), count);
}

#[test]
fn live_runs_are_recorded_as_interrupted_at_shutdown_and_when_ai_is_turned_off() {
    let mut f = fixture(&["a"]);
    let conversation = f.ide.conversation_start("Shutdown").unwrap();
    let run = run_with_consent(&mut f, &conversation, "Keep going");
    f.ide.shutdown();
    let turns = f
        .ide
        .conversation_turns(&conversation, 0, 50)
        .unwrap()
        .turns;
    let last = turns.last().unwrap();
    assert_eq!(last.kind, TurnKind::RunSummary);
    assert!(
        last.text.contains("Interrupted: Sorite is closing"),
        "{}",
        last.text
    );
    assert!(
        f.ide.ai().runs().get(run).unwrap().state.is_terminal(),
        "its record ends too"
    );

    let mut f = fixture(&["a"]);
    let conversation = f.ide.conversation_start("AI off").unwrap();
    run_with_consent(&mut f, &conversation, "Keep going");
    f.ide.set_ai_enabled(false);
    assert_eq!(live(&f.ide), 0, "AI off ends every run");
    f.ide.set_ai_enabled(true);
    f.ide
        .activate_ai_workbench(ActivationCause::ConversationTab)
        .unwrap();
    let turns = f
        .ide
        .conversation_turns(&conversation, 0, 50)
        .unwrap()
        .turns;
    assert!(
        turns
            .last()
            .unwrap()
            .text
            .contains("Interrupted: AI was turned off"),
        "written before the store closed"
    );
}

#[test]
fn a_run_records_its_folders_and_goes_stale_when_one_changes() {
    let mut f = fixture(&["a"]);
    let run = start(&mut f, "look", false).unwrap();
    assert!(!f.ide.ai().agent_stale(&f.ide, run));
    let roots = &f.ide.ai().agent_slot(run).unwrap().roots;
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].0, f.roots[0]);
    f.ide.set_workspace_trust(false).unwrap();
    assert!(
        f.ide.ai().agent_stale(&f.ide, run),
        "trust change: new epoch"
    );
}

fn chat(f: &mut Fixture, text: &str) -> ide_core::conversation_store::ConversationId {
    use ide_core::ai::registry::Purpose;
    let preview = f
        .ide
        .with_ai(|ai, ide| ai.ask(ide, None, Purpose::Chat, text))
        .unwrap();
    let id = f.ide.chat_send(preview).unwrap();
    wait(&mut f.ide, "the answer", |ide| ide.ai().idle());
    id
}

#[test]
fn a_chat_in_a_conversation_keeps_its_turns_there_and_resumes_from_them() {
    let mut f = fixture(&["a"]);
    // Unbound: the first question makes the conversation.
    assert!(f.ide.chat_conversation().is_none());
    let id = chat(&mut f, "what does one do");
    assert_eq!(f.ide.chat_conversation(), Some(&id));
    let page = f.ide.conversation_turns(&id, 0, 16).unwrap();
    let kinds: Vec<TurnKind> = page.turns.iter().map(|t| t.kind).collect();
    assert_eq!(kinds, [TurnKind::Prompt, TurnKind::Answer]);
    assert_eq!(page.turns[0].text, "what does one do");
    assert!(page.turns[1].text.contains("Look at the code"));
    // A second question in the same conversation sends the first pair.
    chat(&mut f, "and then");
    assert_eq!(f.ide.conversation(&id).unwrap().turns, 4);
    let last = f.requests.lock().unwrap().last().cloned().unwrap();
    assert!(last.contains("what does one do"), "history sent: {last}");

    // A new chat starts without history; binding back loads it.
    f.ide.chat_bind(None).unwrap();
    assert!(f.ide.ai().chat.history.messages().is_empty());
    let other = chat(&mut f, "something else");
    assert_ne!(other, id);
    let last = f.requests.lock().unwrap().last().cloned().unwrap();
    assert!(!last.contains("what does one do"), "no history: {last}");
    f.ide.chat_bind(Some(id.clone())).unwrap();
    assert_eq!(f.ide.ai().chat.history.messages().len(), 4);
    assert!(f.ide.ai().chat.turns.is_empty(), "the chat starts afresh");

    // Moving while an answer is written is refused.
    use ide_core::ai::registry::Purpose;
    let preview = f
        .ide
        .with_ai(|ai, ide| ai.ask(ide, None, Purpose::Chat, "slow"))
        .unwrap();
    f.ide.chat_send(preview).unwrap();
    assert!(f.ide.chat_bind(Some(other.clone())).is_err());
    assert_eq!(f.ide.chat_conversation(), Some(&id));
    wait(&mut f.ide, "the answer", |ide| ide.ai().idle());
    f.ide.chat_bind(Some(other)).unwrap();
}

/// AG-010: an agent run asks for an agent session; the person sees the
/// host's draft, may decline it, and approves an edited version that can
/// only narrow what was asked. The run's tool calls are then made in the
/// session, at its current generation.
#[test]
fn a_run_asks_for_an_agent_session_and_the_person_decides() {
    use ide_core::agent_sessions::AgentSessionState;
    use ide_core::contracts::wire::{CharterRequest, OperationClass, RootId};
    let mut f = fixture(&["api"]);
    let run = start(&mut f, "find the bug", false).unwrap();
    let root = RootId(f.ide.roots()[0].id().0);
    let request = CharterRequest {
        roots: vec![root, RootId(9999)],
        configurations: Vec::new(),
        tests: Vec::new(),
        classes: vec!["debug.observe".into(), "debug.breakpoints".into()],
        budgets: None,
        purpose: "look at the total".into(),
    };
    f.ide.agent_request_charter(run, &request).unwrap();
    let draft = f.ide.agent_charter_request(run).unwrap().clone();
    assert_eq!(draft.unknown, vec!["folder 9999".to_owned()]);
    assert!(!draft.record_values && !draft.include_conditional_breakpoints);
    let tools_run = f.ide.ai().agent_slot(run).unwrap().agent.tools.run();
    assert_eq!(draft.run, tools_run);

    // Declined: nothing is created.
    f.ide.agent_decline_charter(run);
    assert!(f.ide.agent_charter_request(run).is_none());
    assert!(f.ide.agent_sessions().is_empty());

    // Approved as edited: the person removes a class; a class the agent
    // never asked for, another run and another route are not taken.
    f.ide.agent_request_charter(run, &request).unwrap();
    let mut edited = f.ide.agent_charter_request(run).unwrap().clone();
    edited.classes.remove(&OperationClass::DebugBreakpoints);
    edited.classes.insert(OperationClass::DebugLaunch);
    edited.run = 424242;
    edited.route.model = "other".into();
    let id = f.ide.agent_approve_charter_request(run, edited).unwrap();
    assert!(f.ide.agent_charter_request(run).is_none());
    let session = f.ide.agent_session(id).unwrap();
    assert_eq!(session.charter.run(), tools_run);
    assert_eq!(session.charter.route().model, "m");
    assert_eq!(
        session
            .charter
            .classes()
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![OperationClass::DebugObserve]
    );
    let bound = |ide: &Ide| {
        ide.ai()
            .agent_slot(run)
            .unwrap()
            .agent
            .tools
            .agent_binding()
    };
    assert_eq!(
        bound(&f.ide).map(|b| (b.session, b.generation)),
        Some((id, session.generation))
    );

    // One session per run; a transition moves the binding to the new
    // generation.
    assert!(f.ide.agent_request_charter(run, &request).is_err());
    f.ide.interrupt_agent_session(id, false).unwrap();
    let after = f.ide.agent_session(id).unwrap();
    assert!(matches!(after.state, AgentSessionState::Paused { .. }));
    assert_eq!(bound(&f.ide).unwrap().generation, after.generation);

    // The audit exports as JSON to a new file, never over an existing one.
    let out = f.roots[0].join("audit.json");
    f.ide.agent_audit_export_to(id, &out).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
    assert_eq!(json["format"], 1);
    assert!(json["records"].as_array().is_some_and(|r| !r.is_empty()));
    assert!(
        f.ide
            .agent_audit_export_to(id, &out)
            .unwrap_err()
            .contains("exists")
    );

    // Ending the session unbinds the run; AI off refuses new requests.
    f.ide.end_agent_session(id);
    let end = Instant::now() + Duration::from_secs(20);
    while bound(&f.ide).is_some() {
        assert!(Instant::now() < end, "still bound");
        f.ide.poll(Instant::now());
        thread::sleep(Duration::from_millis(5));
    }
    f.ide.set_ai_enabled(false);
    assert!(f.ide.agent_request_charter(run, &request).is_err());
}

/// P4-034B: files a run opened for analysis are given up when the run
/// ends, and only that run's.
#[test]
fn files_opened_for_analysis_end_with_the_run_that_opened_them() {
    let mut f = fixture(&["a"]);
    let writer = start(&mut f, "fix it", true).unwrap();
    let reader = start(&mut f, "explain it", false).unwrap();
    fs::write(f.roots[0].join("src/two.rs"), "pub fn two() {}\n").unwrap();
    for (run, paths) in [
        (writer, &["src/lib.rs", "src/two.rs"][..]),
        (reader, &["src/lib.rs"]),
    ] {
        let cx = f.ide.ai().agent_slot(run).unwrap().agent.tools.context();
        for path in paths {
            f.ide
                .call_capability(
                    &cx,
                    "sorite.open_for_analysis",
                    serde_json::json!({"path": path}),
                )
                .unwrap();
        }
    }
    let open = |ide: &Ide| ide.documents().count();
    wait(&mut f.ide, "the files to be read", |ide| open(ide) == 2);
    assert_eq!(f.ide.editor_documents().count(), 0);
    f.ide.with_ai(|ai, ide| ai.agent_end(ide, writer, "enough"));
    wait(&mut f.ide, "the writer's file to close", |ide| {
        open(ide) == 1
    });
    assert_eq!(f.ide.analysis_leases()[0].holders.len(), 1);
    f.ide.with_ai(|ai, ide| ai.agent_end(ide, reader, "done"));
    wait(&mut f.ide, "the last file to close", |ide| open(ide) == 0);
    assert!(f.ide.analysis_leases().is_empty());
}
