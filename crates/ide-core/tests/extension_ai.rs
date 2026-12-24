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
use ide_core::extensions::ExtensionState;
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
