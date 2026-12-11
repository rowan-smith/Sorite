//! AI over the bridge, against a loopback OpenAI-compatible fake provider:
//! the exact preview, approval by id only, streaming, cancel, edit answers
//! as reviewed proposals, the AI switch, inline suggestions behind the
//! folder's opt-in, and nothing of the provider's settings in what the page
//! reads. The native confirmations the Tauri host shows are the `*_approved`
//! calls here.

use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use sorite_web::ai::{AiStart, AiStateReply, InlineReply, WirePurpose, WireRole, WireSetup};
use sorite_web::navigation::ReviewOutcome;
use sorite_web::owner::{Owner, OwnerHandle, OwnerOptions};
use sorite_web::protocol::{BridgeError, Event};

/// Builds a reply's chunks from the request body.
type EchoFn = Box<dyn Fn(&str) -> Vec<String> + Send>;
/// Builds a tool call (name, arguments) from the request body.
type ToolFn = Box<dyn Fn(&str) -> (String, serde_json::Value) + Send>;

enum Reply {
    /// Stream these chunks, waiting `pause` before the end.
    Stream(Vec<String>, Duration),
    /// Build the chunks from the request body.
    Echo(EchoFn),
    /// Call a tool.
    Tool(ToolFn),
}

struct FakeAi {
    url: String,
    requests: Arc<Mutex<Vec<String>>>,
}

fn read_http(stream: &mut TcpStream) -> String {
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
                return String::from_utf8_lossy(&data[end + 4..end + 4 + length]).into_owned();
            }
        }
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return String::new(),
            Ok(n) => data.extend_from_slice(&buf[..n]),
        }
    }
}

/// Answers requests in order, each connection on its own thread.
fn fake_ai(replies: Vec<Reply>) -> FakeAi {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let replies = Arc::new(Mutex::new(replies.into_iter().collect::<VecDeque<_>>()));
    let seen = Arc::clone(&requests);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let seen = Arc::clone(&seen);
            let replies = Arc::clone(&replies);
            std::thread::spawn(move || {
                let body = read_http(&mut stream);
                seen.lock().unwrap().push(body.clone());
                let reply = replies.lock().unwrap().pop_front();
                let (chunks, pause) = match reply {
                    Some(Reply::Stream(chunks, pause)) => (chunks, pause),
                    Some(Reply::Tool(f)) => {
                        let (name, args) = f(&body);
                        let call = serde_json::json!({"choices": [{"index": 0, "delta": {"tool_calls": [{
                            "index": 0, "id": "call1", "type": "function",
                            "function": {"name": name, "arguments": args.to_string()}}]}}]});
                        let end = serde_json::json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]});
                        let text = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {call}\n\ndata: {end}\n\ndata: [DONE]\n\n"
                        );
                        let _ = stream.write_all(text.as_bytes());
                        let _ = stream.shutdown(Shutdown::Write);
                        return;
                    }
                    Some(Reply::Echo(f)) => (f(&body), Duration::ZERO),
                    None => (vec!["(no scripted reply)".into()], Duration::ZERO),
                };
                let mut out = String::from(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
                );
                for chunk in chunks {
                    let event =
                        serde_json::json!({"choices": [{"index": 0, "delta": {"content": chunk}}]});
                    out.push_str(&format!("data: {event}\n\n"));
                }
                if stream.write_all(out.as_bytes()).is_err() {
                    return;
                }
                let _ = stream.flush();
                std::thread::sleep(pause);
                let end = serde_json::json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]});
                let _ = stream.write_all(format!("data: {end}\n\ndata: [DONE]\n\n").as_bytes());
                let _ = stream.shutdown(Shutdown::Write);
            });
        }
    });
    FakeAi { url, requests }
}

/// An edit plan for `main.rs`, echoing the revision the request shared.
fn plan_reply(body: &str) -> Vec<String> {
    let revision = body
        .split("revision=\\\"")
        .nth(1)
        .and_then(|r| r.split('\\').next())
        .unwrap_or("0")
        .to_owned();
    let plan = serde_json::json!({
        "explanation": "Rename the call",
        "evidence": ["old is renamed"],
        "conflicts": [],
        "changes": [{"path": "main.rs", "revision": revision, "edits": [
            {"start_line": 2, "end_line": 2, "old_text": "    old();\n", "new_text": "    renamed();\n"}
        ]}],
        "new_files": []
    })
    .to_string();
    let mid = plan.len() / 2;
    let split = (0..=mid).rev().find(|i| plan.is_char_boundary(*i)).unwrap();
    vec![plan[..split].to_owned(), plan[split..].to_owned()]
}

const MAIN: &str = "fn main() {\n    old();\n}\n\nfn old() {}\n";

/// AI requests are limited across the whole process (4 at once), so
/// tests that run requests take turns rather than use up each other's
/// slots.
static SERIAL: Mutex<()> = Mutex::new(());

struct Session {
    _dir: tempfile::TempDir,
    owner: OwnerHandle,
    g: String,
    events: mpsc::Receiver<Event>,
    /// Dropped last (fields drop in order), after the owner has
    /// cancelled this test's requests.
    _serial: std::sync::MutexGuard<'static, ()>,
}

impl Session {
    fn call<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Owner) -> Result<R, BridgeError> + Send + 'static,
    ) -> Result<R, BridgeError> {
        self.owner.call_blocking(&self.g, f)
    }

    fn state(&self) -> AiStateReply {
        self.call(|o| Ok(o.ai_state())).unwrap()
    }

    /// Re-read the state on each event until `ok`.
    fn until(&self, what: &str, ok: impl Fn(&AiStateReply) -> bool) -> AiStateReply {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let state = self.state();
            if ok(&state) {
                return state;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {:?}",
                state.chat
            );
            let _ = self.events.recv_timeout(Duration::from_millis(200));
        }
    }

    fn open(&self, path: &str) -> String {
        let path = path.to_owned();
        self.owner
            .call_deferred_blocking(&self.g, move |o, r| o.open_document(&path, None, r))
            .unwrap()
            .doc
    }

    fn text(&self, doc: &str) -> String {
        let d = doc.to_owned();
        self.call(move |o| o.document_snapshot(&d)).unwrap().text
    }
}

fn session(settings: Option<String>) -> Session {
    let serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("main.rs"), MAIN).unwrap();
    let config = dir.path().join("config");
    fs::create_dir_all(&config).unwrap();
    if let Some(settings) = settings {
        fs::write(config.join("settings.toml"), settings).unwrap();
    }
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(config),
        workspace: Some(ws),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let (tx, events) = mpsc::channel();
    owner
        .call_blocking(&g, move |o| {
            o.set_sink(Box::new(move |e| {
                let _ = tx.send(e);
            }));
            Ok(())
        })
        .unwrap();
    Session {
        _serial: serial,
        _dir: dir,
        owner,
        g,
        events,
    }
}

fn settings(url: &str) -> String {
    format!(
        "[ai]\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"{url}\"\nmodels = [\"m\"]\n\n[ai.routes]\nchat = \"local/m\"\ninline = \"local/m\"\nedit = \"local/m\"\n"
    )
}

fn sharing(s: &Session, on: bool) {
    s.call(move |o| {
        o.ide.set_workspace_sharing(on).unwrap();
        Ok(())
    })
    .unwrap();
}

fn preview_id(start: AiStart) -> String {
    match start {
        AiStart::Preview { id } => id,
        other => panic!("no preview: {other:?}"),
    }
}

#[test]
fn without_a_provider_ai_explains_setup() {
    let s = session(None);
    let state = s.state();
    assert!(
        matches!(&state.setup, WireSetup::NotConfigured { message } if message.contains("[ai]")),
        "{:?}",
        state.setup
    );
    let start = s
        .call(|o| o.ai_ask(WirePurpose::Chat, "hello", None))
        .unwrap();
    assert!(
        matches!(&start, AiStart::Refused { message } if message.starts_with("AI is not set up")),
        "{start:?}"
    );
    assert!(state.preview.is_none() && state.agent_cost_known.is_none());
}

#[test]
fn chat_previews_exactly_sends_by_id_streams_and_cancels() {
    let ai = fake_ai(vec![
        Reply::Stream(vec!["It calls ".into(), "old.".into()], Duration::ZERO),
        Reply::Stream(vec!["slow".into()], Duration::from_secs(30)),
    ]);
    let s = session(Some(settings(&ai.url)));
    let doc = s.open("main.rs");
    assert!(matches!(s.state().setup, WireSetup::Ready));

    // Sharing folder content is the folder's permission (allowed by
    // default, every request still previewed): refused while denied.
    sharing(&s, false);
    let err = s.call(|o| o.ai_attach_file("main.rs")).unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
    assert!(s.state().chat.attachments.is_empty());
    sharing(&s, true);
    s.call(|o| o.ai_attach_file("main.rs")).unwrap();

    let err = s.call(|o| o.ai_attach_file("../outside.rs")).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let d = doc.clone();
    let id = preview_id(
        s.call(move |o| o.ai_ask(WirePurpose::Chat, "What does it do?", Some(&d)))
            .unwrap(),
    );
    let state = s.state();
    let preview = state.preview.clone().unwrap();
    assert_eq!(preview.id, id);
    assert!(preview.destination.contains(&ai.url), "{preview:?}");
    assert!(preview.text.contains("What does it do?"));
    assert!(preview.text.contains("old();"), "the attached file");
    assert_eq!(state.chat.attachments, vec!["main.rs".to_owned()]);
    // The page never reads provider settings or secrets.
    let json = serde_json::to_string(&state).unwrap();
    assert!(!json.contains("SORITE_TEST_UNSET_KEY") && !json.contains("api_key"));
    // The native confirmation names the destination and the files.
    let i = id.clone();
    let summary = s.call(move |o| o.ai_send_summary(&i)).unwrap();
    assert!(
        summary.contains(&ai.url) && summary.contains("main.rs"),
        "{summary}"
    );

    // Only the open preview's id sends; nothing went out before.
    let err = s.call(|o| o.ai_send_approved("999")).unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
    let err = s.call(|o| o.ai_send_approved("x")).unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    assert!(ai.requests.lock().unwrap().is_empty());
    let i = id.clone();
    s.call(move |o| o.ai_send_approved(&i)).unwrap();
    let state = s.until("the answer", |st| st.chat.status == "Done");
    let last = state.chat.turns.last().unwrap();
    assert_eq!(last.role, WireRole::Assistant);
    assert_eq!(last.text, "It calls old.");
    assert!(state.chat.can_retry && !state.chat.busy && state.preview.is_none());
    assert_eq!(ai.requests.lock().unwrap().len(), 1);
    assert!(ai.requests.lock().unwrap()[0].contains("What does it do?"));
    // A sent preview cannot be sent again.
    let err = s.call(move |o| o.ai_send_approved(&id)).unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");

    // A preview is bound to the permissions it was made under.
    let id = preview_id(
        s.call(|o| o.ai_ask(WirePurpose::Chat, "Again?", None))
            .unwrap(),
    );
    sharing(&s, false);
    let i = id.clone();
    let err = s.call(move |o| o.ai_send_approved(&i)).unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
    assert_eq!(ai.requests.lock().unwrap().len(), 1, "nothing sent");
    sharing(&s, true);

    // Cancel a slow answer.
    let id = preview_id(s.call(|o| Ok(o.ai_retry())).unwrap());
    s.call(move |o| o.ai_send_approved(&id)).unwrap();
    s.until("the answer to start", |st| st.chat.busy);
    s.call(|o| {
        o.ai_cancel();
        Ok(())
    })
    .unwrap();
    s.until("the cancel", |st| st.chat.status == "Cancelled");

    // Off: previews are dropped and nothing is prepared.
    let id = preview_id(s.call(|o| Ok(o.ai_retry())).unwrap());
    s.call(|o| {
        o.ai_set_enabled(false);
        Ok(())
    })
    .unwrap();
    let state = s.state();
    assert!(matches!(state.setup, WireSetup::Disabled) && state.preview.is_none());
    let err = s.call(move |o| o.ai_send_approved(&id)).unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)));
    let start = s.call(|o| o.ai_ask(WirePurpose::Chat, "hi", None)).unwrap();
    assert!(
        matches!(&start, AiStart::Refused { message } if message.contains("turned off")),
        "{start:?}"
    );
    s.call(|o| {
        o.ai_set_enabled(true);
        Ok(())
    })
    .unwrap();

    // Clear forgets the conversation.
    s.call(|o| o.ai_clear()).unwrap();
    assert!(s.state().chat.turns.is_empty());
}

#[test]
fn edit_answers_open_a_review_and_apply_only_when_accepted() {
    let ai = fake_ai(vec![
        Reply::Echo(Box::new(plan_reply)),
        Reply::Echo(Box::new(plan_reply)),
    ]);
    let s = session(Some(settings(&ai.url)));
    sharing(&s, true);
    let doc = s.open("main.rs");

    // Closed without applying: nothing changes.
    let d = doc.clone();
    let id = preview_id(
        s.call(move |o| o.ai_edit_selection("rename old to renamed", Some(&d)))
            .unwrap(),
    );
    s.call(move |o| o.ai_send_approved(&id)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if s.call(|o| Ok(o.review_state())).unwrap().is_some() {
            break;
        }
        assert!(Instant::now() < deadline, "no review: {:?}", s.state().chat);
        let _ = s.events.recv_timeout(Duration::from_millis(200));
    }
    let review = s.call(|o| Ok(o.review_state())).unwrap().unwrap();
    assert_eq!(review.explanation, "Rename the call");
    let outcome = s.call(|o| o.review_answer(false, &[])).unwrap();
    assert!(matches!(outcome, ReviewOutcome::Cancelled));
    assert_eq!(s.text(&doc), MAIN);

    // Applied: one change in the buffer, nothing saved.
    let d = doc.clone();
    let id = preview_id(
        s.call(move |o| o.ai_edit_selection("rename old to renamed", Some(&d)))
            .unwrap(),
    );
    s.call(move |o| o.ai_send_approved(&id)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while s.call(|o| Ok(o.review_state())).unwrap().is_none() {
        assert!(Instant::now() < deadline, "no review");
        let _ = s.events.recv_timeout(Duration::from_millis(200));
    }
    let outcome = s.call(|o| o.review_answer(true, &[])).unwrap();
    assert!(matches!(outcome, ReviewOutcome::Applied), "{outcome:?}");
    assert!(s.text(&doc).contains("    renamed();\n"));
    let on_disk = fs::read_to_string(s._dir.path().join("ws/main.rs")).unwrap();
    assert_eq!(on_disk, MAIN, "nothing saved");
}

#[test]
fn inline_suggestions_need_the_opt_in_and_insert_as_one_change() {
    let ai = fake_ai(vec![Reply::Stream(
        vec!["println!(\"hi\");".into()],
        Duration::ZERO,
    )]);
    let s = session(Some(settings(&ai.url)));
    sharing(&s, true);
    let doc = s.open("main.rs");
    let d = doc.clone();
    let reply = s.call(move |o| o.ai_inline_request(&d)).unwrap();
    let InlineReply::NeedsOptIn {
        destination,
        remote,
    } = reply
    else {
        panic!("{reply:?}")
    };
    assert!(destination.contains(&ai.url) && !remote);
    assert!(ai.requests.lock().unwrap().is_empty());
    assert!(!s.state().inline_allowed);

    s.call(|o| o.ai_allow_inline_approved()).unwrap();
    assert!(s.state().inline_allowed);
    let d = doc.clone();
    let reply = s.call(move |o| o.ai_inline_request(&d)).unwrap();
    assert_eq!(reply, InlineReply::Requested);
    let deadline = Instant::now() + Duration::from_secs(20);
    let ghost = loop {
        let d = doc.clone();
        if let Some(ghost) = s.call(move |o| o.ai_ghost(&d)).unwrap() {
            break ghost;
        }
        assert!(Instant::now() < deadline, "no suggestion");
        let _ = s.events.recv_timeout(Duration::from_millis(100));
    };
    assert_eq!(ghost.text, "println!(\"hi\");");
    assert_eq!(ghost.at, 0, "at the caret");
    let d = doc.clone();
    assert!(s.call(move |o| o.ai_accept_ghost(&d)).unwrap());
    assert!(s.text(&doc).starts_with("println!(\"hi\");fn main"));
    let d = doc.clone();
    assert!(s.call(move |o| o.ai_ghost(&d)).unwrap().is_none());

    // Stopping drops the opt-in.
    s.call(|o| {
        o.ai_stop_inline();
        Ok(())
    })
    .unwrap();
    assert!(!s.state().inline_allowed);
}

fn agent_settings(url: &str) -> String {
    format!(
        "[ai]\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"{url}\"\nmodels = [\"m\"]\n\n[ai.providers.model_options.\"m\"]\ntools = true\n\n[ai.routes]\nchat = \"local/m\"\nagent = \"local/m\"\n"
    )
}

#[test]
fn the_agent_plans_waits_for_approval_and_its_proposal_is_reviewed() {
    let ai = fake_ai(vec![
        Reply::Stream(
            vec!["1. Read main.rs\n2. Rename old".into()],
            Duration::ZERO,
        ),
        Reply::Tool(Box::new(|_| {
            (
                "sorite__read_range__v1".into(),
                serde_json::json!({"path": "main.rs", "start_line": 1, "end_line": 5}),
            )
        })),
        Reply::Tool(Box::new(|body| {
            let revision = body
                .split("(revision ")
                .nth(1)
                .and_then(|r| r.split(',').next())
                .unwrap()
                .to_owned();
            (
                "sorite__propose_edit__v1".into(),
                serde_json::json!({"explanation": "rename", "changes": [{"path": "main.rs",
                    "revision": revision, "edits": [{"start_line": 2, "end_line": 2,
                    "old_text": "    old();\n", "new_text": "    renamed();\n"}]}]}),
            )
        })),
        Reply::Stream(vec!["Renamed the call.".into()], Duration::ZERO),
    ]);
    let s = session(Some(agent_settings(&ai.url)));
    let doc = s.open("main.rs");
    assert_eq!(s.state().agent_cost_known, Some(false));

    // Unknown cost must be accepted explicitly.
    let err = s
        .call(|o| o.ai_agent_start("Rename old", false))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
    s.call(|o| o.ai_agent_start("Rename old", true)).unwrap();
    let state = s.until("the plan", |st| {
        st.agent
            .as_ref()
            .is_some_and(|a| matches!(a.step, sorite_web::ai::WireAgentStep::PlanReady { .. }))
    });
    assert!(state.agent.unwrap().destination.contains(&ai.url));
    let first = ai.requests.lock().unwrap()[0].clone();
    assert!(
        !first.contains("fn old"),
        "no workspace content before approval"
    );
    // What the native dialog says.
    let (title, message) = s.call(|o| o.ai_agent_approval()).unwrap();
    assert!(
        title.contains("plan") && message.contains(&ai.url),
        "{title}: {message}"
    );

    s.call(|o| o.ai_agent_approve_approved()).unwrap();
    s.until("the proposal", |st| {
        st.agent
            .as_ref()
            .is_some_and(|a| matches!(a.step, sorite_web::ai::WireAgentStep::ReviewingProposal))
    });
    // Nothing else waits for approval now.
    let err = s.call(|o| o.ai_agent_approve_approved()).unwrap_err();
    assert!(matches!(err, BridgeError::Refused(_)), "{err:?}");
    s.call(|o| o.ai_agent_action(sorite_web::ai::WireAgentAction::Review))
        .unwrap();
    let review = s.call(|o| Ok(o.review_state())).unwrap().expect("a review");
    assert_eq!(review.files.len(), 1);
    assert_eq!(s.text(&doc), MAIN, "nothing changes before applying");
    let outcome = s.call(|o| o.review_answer(true, &[])).unwrap();
    assert!(matches!(outcome, ReviewOutcome::Applied), "{outcome:?}");
    assert!(s.text(&doc).contains("    renamed();"));
    let state = s.until("the end", |st| {
        st.agent
            .as_ref()
            .is_some_and(|a| matches!(a.step, sorite_web::ai::WireAgentStep::Finished { .. }))
    });
    let agent = state.agent.unwrap();
    assert!(
        agent.terminal && agent.files.iter().any(|f| f == "main.rs"),
        "{agent:?}"
    );
    assert!(
        ai.requests
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .contains("The user applied the proposal")
    );
    s.call(|o| o.ai_agent_action(sorite_web::ai::WireAgentAction::New))
        .unwrap();
    assert!(s.state().agent.is_none());
}
