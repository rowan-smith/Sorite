//! EM-011: AI as extensions. Sorite AI's enablement is the AI switch (the
//! old `[ai] enabled` is migrated once), and each model provider kind is a
//! bundled extension: disabled, its providers keep their settings and
//! nothing is sent to them. Loopback fixtures only.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use ide_core::ai::registry::Purpose;
use ide_core::ai_workbench::{AGENTS_VIEW, ActivationCause, SESSIONS_VIEW};
use ide_core::config::ConfigPaths;
use ide_core::conversation_store::TurnKind;
use ide_core::extension_disable::OperationKind;
use ide_core::extensions::ExtensionState;
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};

const PROVIDERS: [&str; 4] = [
    "sorite.openai",
    "sorite.anthropic",
    "sorite.openai-compatible",
    "sorite.local-models",
];

/// Answers each request with a short stream; tells which path it served.
fn serve() -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&data[..end]).to_ascii_lowercase();
                    let length: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    if data.len() >= end + 4 + length {
                        break;
                    }
                }
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => data.extend_from_slice(&buf[..n]),
                }
            }
            let line = String::from_utf8_lossy(&data)
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned();
            if tx.send(line).is_err() {
                return;
            }
            let response = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n\
                 data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"ok\"}}]}\n\n\
                 data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
                 data: [DONE]\n\n";
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
    });
    (url, rx)
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn fixture(settings: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("settings.toml"), settings).unwrap();
    Fixture {
        _dir: dir,
        root,
        config,
    }
}

fn open(f: &Fixture) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    ide.set_workspace_sharing(true).unwrap();
    ide
}

fn ask(ide: &mut Ide, purpose: Purpose) -> Result<(), String> {
    let id = ide.with_ai(|ai, ide| ai.ask(ide, None, purpose, "hello"))?;
    ide.with_ai(|ai, ide| ai.send(ide, id))?;
    let end = Instant::now() + Duration::from_secs(20);
    while !ide.ai().idle() {
        assert!(Instant::now() < end, "timed out waiting for the answer");
        ide.poll(Instant::now());
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

fn state(ide: &Ide, id: &str) -> ExtensionState {
    ide.extensions().get(id).unwrap().state.clone()
}

#[test]
fn sorite_ai_and_each_model_provider_kind_are_bundled_extensions() {
    let f = fixture("[ai]\n");
    let mut ide = open(&f);
    // Lazy: nothing woke them at start-up.
    assert!(!ide.extensions().get("sorite.ai").unwrap().is_active());
    let view = ide.extensions_view("@bundled");
    for id in std::iter::once("sorite.ai").chain(PROVIDERS) {
        let row = view.rows.iter().find(|r| r.id == id).expect(id);
        assert!(row.categories.contains(&"ai"), "{id}: {:?}", row.categories);
        assert_eq!(state(&ide, id), ExtensionState::Enabled, "{id}");
    }
    // First use wakes them; each provider kind binds the new contract and
    // is available. Waking them refreshes only the capability states: no
    // language, theme or appearance rebuild (which restarts discovery).
    ide.take_invalidations();
    ide.activate_ai_workbench(ActivationCause::View(SESSIONS_VIEW.into()))
        .unwrap();
    let marked = ide.take_invalidations();
    assert!(
        !marked
            .iter()
            .any(|i| matches!(i, ide_core::invalidations::Invalidation::Appearance { .. })),
        "{marked:?}"
    );
    for id in PROVIDERS {
        let states = ide.capability_states();
        let state = states
            .iter()
            .find(|c| c.extension == id && c.binding.contract == "sorite.ai.models")
            .unwrap_or_else(|| panic!("{id} binds sorite.ai.models"));
        assert_eq!(
            state.status,
            ide_core::extensions::contracts::BindingStatus::Available,
            "{id}"
        );
    }
    assert!(ide.ai_enabled());
    assert!(ide.extensions().get("sorite.ai").unwrap().is_active());
}

#[test]
fn the_old_ai_switch_is_migrated_once_into_sorite_ais_enablement() {
    let f = fixture("[ai]\nenabled = false\n");
    let mut ide = open(&f);
    assert!(!ide.ai_enabled());
    assert_eq!(state(&ide, "sorite.ai"), ExtensionState::Disabled);
    // Providers stay enabled by preference; they lack their requirement.
    assert!(matches!(
        state(&ide, "sorite.anthropic"),
        ExtensionState::MissingDependency(_)
    ));
    // Turning AI on is enabling Sorite AI; the old key is never written.
    ide.set_ai_enabled(true);
    assert!(ide.ai_enabled());
    assert_eq!(state(&ide, "sorite.ai"), ExtensionState::Enabled);
    assert_eq!(state(&ide, "sorite.anthropic"), ExtensionState::Enabled);
    let saved = fs::read_to_string(ide.config_paths().settings()).unwrap();
    let table: toml::Table = saved.parse().unwrap();
    assert!(
        !table["ai"].as_table().unwrap().contains_key("enabled"),
        "{saved}"
    );
    assert!(saved.contains("[ai]"), "the AI settings stay: {saved}");
    drop(ide);
    // An explicit preference wins over a stale old key.
    fs::write(f.config.join("settings.toml"), "[ai]\nenabled = false\n").unwrap();
    let mut prefs = fs::read_to_string(f.config.join("settings.toml")).unwrap();
    prefs.insert_str(0, "enabled_extensions = [\"sorite.ai\"]\n");
    fs::write(f.config.join("settings.toml"), prefs).unwrap();
    let ide = open(&f);
    assert!(ide.ai_enabled(), "the preference wins");
}

#[test]
fn disabling_sorite_ai_ends_ai_and_keeps_its_settings_and_conversations() {
    let f = fixture(
        "[ai]\n\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodels = [\"small\"]\n\n[ai.routes]\nchat = \"local/small\"\n",
    );
    let mut ide = open(&f);
    ide.activate_ai_workbench(ActivationCause::View(AGENTS_VIEW.into()))
        .unwrap();
    assert!(ide.extensions().get("sorite.ai").unwrap().is_active());
    assert!(
        ide.extensions()
            .get("sorite.local-models")
            .unwrap()
            .is_active()
    );
    let conversation = ide.conversation_start("kept").unwrap();
    assert!(ide.presentation().view(AGENTS_VIEW).is_some());

    ide.set_extension_enabled("sorite.ai", false).unwrap();
    assert!(!ide.ai_enabled());
    assert!(ide.presentation().view(AGENTS_VIEW).is_none());
    assert!(ide.presentation().view(SESSIONS_VIEW).is_none());
    assert!(ide.commands().get("sorite.ai.newConversation").is_none());
    assert!(ide.ai_workbench_activation().is_none());
    assert!(
        ide.activate_ai_workbench(ActivationCause::View(AGENTS_VIEW.into()))
            .is_err()
    );
    assert!(
        ide.conversation_list(false, false).is_empty(),
        "store closed"
    );
    assert!(
        ide.with_ai(|ai, ide| ai.ask(ide, None, Purpose::Chat, "hi"))
            .is_err()
    );
    // Settings and providers kept.
    let saved = fs::read_to_string(ide.config_paths().settings()).unwrap();
    assert!(saved.contains("kind = \"local\""), "{saved}");
    assert!(saved.contains("sorite.ai"), "{saved}");

    ide.set_extension_enabled("sorite.ai", true).unwrap();
    assert!(ide.ai_enabled());
    ide.activate_ai_workbench(ActivationCause::View(AGENTS_VIEW.into()))
        .unwrap();
    let kept = ide.conversation_list(false, false);
    assert!(
        kept.iter().any(|c| c.id == conversation),
        "conversations kept"
    );
}

#[test]
fn a_disabled_provider_kind_sends_nothing_and_the_others_still_work() {
    let (url, requests) = serve();
    let f = fixture(&format!(
        "[ai]\n\n[[ai.providers]]\nid = \"near\"\nkind = \"local\"\nbase_url = \"{url}/local/v1\"\nmodels = [\"m\"]\n\n[[ai.providers]]\nid = \"other\"\nkind = \"openai-compatible\"\nbase_url = \"{url}/compat/v1\"\nmodels = [\"m\"]\n\n[ai.routes]\nchat = \"near/m\"\n"
    ));
    let mut ide = open(&f);
    ask(&mut ide, Purpose::Chat).unwrap();
    let line = requests.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(line.contains("/local/"), "{line}");

    ide.set_extension_enabled("sorite.local-models", false)
        .unwrap();
    let refused = ask(&mut ide, Purpose::Chat).unwrap_err();
    assert!(refused.contains("sorite.local-models"), "{refused}");
    thread::sleep(Duration::from_millis(100));
    assert!(requests.try_recv().is_err(), "nothing was sent");
    // The other kind still works, and settings are untouched.
    ide.set_ai_route("chat", "other", "m").unwrap();
    ask(&mut ide, Purpose::Chat).unwrap();
    let line = requests.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(line.contains("/compat/"), "{line}");
    let saved = fs::read_to_string(ide.config_paths().settings()).unwrap();
    assert!(saved.contains("id = \"near\""), "{saved}");

    ide.set_extension_enabled("sorite.local-models", true)
        .unwrap();
    ide.set_ai_route("chat", "near", "m").unwrap();
    ask(&mut ide, Purpose::Chat).unwrap();
    let line = requests.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(line.contains("/local/"), "{line}");
}

/// Holds every connection open after a first piece of text, until told to
/// finish; tells which path each request used.
fn serve_held() -> (String, mpsc::Receiver<String>, mpsc::Sender<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    let (finish, finished) = mpsc::channel::<()>();
    thread::spawn(move || {
        let mut held = Vec::new();
        for _ in 0..2 {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            while !data.windows(7).any(|w| w == b"stream\"") {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => data.extend_from_slice(&buf[..n]),
                }
            }
            let line = String::from_utf8_lossy(&data)
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned();
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n\
                 data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"early\"}}]}\n\n",
            );
            held.push(stream);
            if tx.send(line).is_err() {
                return;
            }
        }
        let _ = finished.recv();
        for mut stream in held {
            let _ = stream.write_all(
                b"data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\" late\"}}]}\n\n\
                 data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
                 data: [DONE]\n\n",
            );
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
    });
    (url, rx, finish)
}

/// P4-035: disabling one model provider names and ends its requests only.
/// Another provider's running request finishes, the audit and the token
/// budget stay, and nothing late reaches the chat.
#[test]
fn disabling_a_provider_ends_only_its_requests() {
    let (url, requests, finish) = serve_held();
    let f = fixture(&format!(
        "[ai]\n\n[[ai.providers]]\nid = \"near\"\nkind = \"local\"\nbase_url = \"{url}/local/v1\"\nmodels = [\"m\"]\n\n[[ai.providers]]\nid = \"other\"\nkind = \"openai-compatible\"\nbase_url = \"{url}/compat/v1\"\nmodels = [\"m\"]\n\n[ai.routes]\nchat = \"near/m\"\n"
    ));
    let mut ide = open(&f);
    let id = ide
        .with_ai(|ai, ide| ai.ask(ide, None, Purpose::Chat, "hello"))
        .unwrap();
    ide.with_ai(|ai, ide| ai.send(ide, id)).unwrap();
    let line = requests.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(line.contains("/local/"), "{line}");
    let other = ide.with_ai(|ai, ide| {
        let service = ai.service_mut().unwrap();
        let prepared = service
            .prepare_request_to(
                ide,
                Purpose::Chat,
                Some(&ide_core::ai::registry::Route {
                    provider: ide_core::ai::registry::AiProviderId::new("other").unwrap(),
                    model: ide_core::ai::registry::ModelId::new("m").unwrap(),
                }),
                "question",
                ide_core::ai::model::ModelRequest::from_messages(vec![ide_core::ai::ChatMessage {
                    role: "user",
                    content: "hello".into(),
                }]),
                ide_core::ai::permission::Operation::ShareSelection,
                Vec::new(),
            )
            .unwrap();
        service.send(ide, prepared, Instant::now()).unwrap()
    });
    let line = requests.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(line.contains("/compat/"), "{line}");
    let spent = ide.ai().token_budget().unwrap().spent;

    // The plan names the request, and only the disabled provider's.
    let plan = ide.extension_disable_plan("sorite.local-models").unwrap();
    assert_eq!(plan.operations.len(), 1, "{:?}", plan.operations);
    assert_eq!(plan.operations[0].kind, OperationKind::AiRequest);
    assert_eq!(plan.operations[0].title, "near/m");

    ide.set_extension_enabled("sorite.local-models", false)
        .unwrap();
    ide.poll(Instant::now());
    let status = ide.ai().chat.status.clone();
    assert!(
        status.starts_with("Cancelled") && status.contains("sorite.local-models"),
        "{status}"
    );
    let service = ide.ai().service().expect("the service is kept");
    assert_eq!(service.active_jobs(), 1, "the other request runs on");
    assert!(ide.ai().token_budget().unwrap().spent >= spent);

    finish.send(()).unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while ide.ai().service().unwrap().active_jobs() > 0 {
        assert!(Instant::now() < end, "timed out waiting for the answer");
        ide.poll(Instant::now());
        thread::sleep(Duration::from_millis(5));
    }
    let audit: Vec<_> = ide.ai().service().unwrap().audit().cloned().collect();
    assert_eq!(audit.len(), 2);
    assert!(audit[0].outcome.contains("sorite.local-models"));
    assert_eq!(audit[1].job, other);
    assert_eq!(audit[1].outcome, "finished");
    let shown: String = ide.ai().chat.turns.iter().map(|t| t.text.clone()).collect();
    assert!(!shown.contains("late"), "{shown}");
}

/// P4-040: AI is turned off and on again while an answer streams, turns
/// are being stored, the text of all conversations is searched and files
/// are saved. Every turn given to the store is there afterwards, nothing
/// of AI runs on, and the rest of Sorite does not notice.
#[test]
fn turning_ai_off_while_everything_is_busy_loses_nothing() {
    let (url, requests) = serve();
    let f = fixture(&format!(
        "[ai]\n\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"{url}/v1\"\nmodels = [\"m\"]\n\n[ai.routes]\nchat = \"local/m\"\n"
    ));
    let mut ide = open(&f);
    let file = ide.open_file(&f.root.join("main.rs")).unwrap();
    let cause = || ActivationCause::View(AGENTS_VIEW.into());
    ide.activate_ai_workbench(cause()).unwrap();
    let mut talks: Vec<(_, Vec<String>)> = Vec::new();
    for n in 0..8 {
        let first = format!("conversation {n}");
        talks.push((ide.conversation_start(&first).unwrap(), vec![first]));
    }
    let mut asked = 0;
    for round in 0..30 {
        for (n, (id, turns)) in talks.iter_mut().enumerate() {
            let text = format!("round {round} of {n} {}", "needle ".repeat(300));
            ide.conversation_append(id, TurnKind::Answer, &text)
                .unwrap();
            turns.push(text);
        }
        assert!(ide.conversation_search("needle", true, false).is_ok());
        let id = ide
            .with_ai(|ai, ide| ai.ask(ide, None, Purpose::Chat, "hello"))
            .unwrap();
        ide.with_ai(|ai, ide| ai.send(ide, id)).unwrap();
        asked += 1;
        ide.edit(file, EditCommand::Type(format!("// {round}\n")));
        ide.save_async(file).unwrap();
        // Off at a different moment each time.
        for _ in 0..round % 5 {
            ide.poll(Instant::now());
            thread::sleep(Duration::from_millis(round % 3));
        }
        ide.set_ai_enabled(false);
        assert!(!ide.ai_enabled(), "round {round}");
        assert!(ide.conversation_search("needle", true, false).is_err());
        // The request was cancelled; the next poll delivers its end.
        ide.poll(Instant::now());
        assert!(ide.ai().idle(), "round {round}");
        ide.wait_for_background(Duration::from_secs(10));
        ide.poll(Instant::now());
        assert!(!ide.document(file).unwrap().is_dirty(), "round {round}");
        ide.set_ai_enabled(true);
        ide.activate_ai_workbench(cause()).unwrap();
        for (id, turns) in &talks {
            let stored = ide.conversation_turns(id, 0, 1000).unwrap().turns;
            let stored: Vec<&str> = stored.iter().map(|t| t.text.as_str()).collect();
            assert_eq!(&stored, turns, "round {round}");
        }
        assert_eq!(ide.conversation_problems(), Vec::<String>::new());
    }
    // Nothing was asked behind the person's back.
    assert!(requests.try_iter().count() <= asked);
    drop(ide);
    // And all of it is on the disk.
    let mut ide = open(&f);
    ide.activate_ai_workbench(cause()).unwrap();
    for (id, turns) in &talks {
        assert_eq!(
            ide.conversation_turns(id, 0, 1000).unwrap().turns.len(),
            turns.len()
        );
    }
}
