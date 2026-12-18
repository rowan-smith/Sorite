//! AI provider keys in the credential service (Phase 3 036): a provider
//! with `api_key_store` reads its key from the store, never from a file;
//! a changed key is used by the next request; a removed key stops
//! requests with a clear reason. Loopback fixture only; no hosted service
//! or real key.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use ide_core::ai::registry::Purpose;
use ide_core::config::ConfigPaths;
use ide_core::credentials::{CredentialChoice, MemoryStore};
use ide_core::{Ide, IdeOptions};

/// Answers each request with a short OpenAI-compatible stream and reports
/// the request head (lower case).
fn serve() -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            let head = loop {
                if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&data[..end]).to_ascii_lowercase();
                    let length: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    if data.len() >= end + 4 + length {
                        break head;
                    }
                }
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break String::new(),
                    Ok(n) => data.extend_from_slice(&buf[..n]),
                }
            };
            if tx.send(head).is_err() {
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

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        ide.poll(Instant::now());
        thread::sleep(Duration::from_millis(5));
    }
}

/// Ask in the chat and send the preview; the head the fixture received.
fn ask(ide: &mut Ide, requests: &mpsc::Receiver<String>) -> Result<String, String> {
    let id = ide.with_ai(|ai, ide| ai.ask(ide, None, Purpose::Chat, "hello"))?;
    ide.with_ai(|ai, ide| ai.send(ide, id))?;
    let head = requests
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| "nothing reached the fixture".to_owned())?;
    wait(ide, "the answer", |ide| ide.ai().idle());
    Ok(head)
}

#[test]
fn a_stored_key_is_sent_changed_and_removed_through_the_credential_store() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(&root).unwrap();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    let (url, requests) = serve();
    fs::write(
        config.join("settings.toml"),
        format!(
            "[ai]\nenabled = true\nbase_url = \"{url}\"\nmodel = \"m\"\napi_key_store = true\n"
        ),
    )
    .unwrap();
    let store = Arc::new(MemoryStore::default());
    let mut options = IdeOptions::new(ConfigPaths::at(&config));
    options.credentials = CredentialChoice::Store(store.clone());
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    assert_eq!(
        ide.settings().ai.as_ref().unwrap().stored_key_providers(),
        ["default"]
    );

    // No key yet: nothing is sent, and the reason says where to set it.
    ide.with_ai(|ai, ide| ai.ensure_service(ide)).unwrap();
    wait(&mut ide, "the credential service", |ide| {
        ide.credential_status().loaded
    });
    let err = ask(&mut ide, &requests).unwrap_err();
    assert!(err.contains("credential store"), "{err}");
    assert!(requests.try_recv().is_err());

    ide.set_ai_key("default", Some("sk-synthetic-one".into()))
        .unwrap();
    assert_eq!(ide.ai_key_names(), ["default"]);
    let head = ask(&mut ide, &requests).unwrap();
    assert!(
        head.contains("authorization: bearer sk-synthetic-one"),
        "{head}"
    );

    // A changed key is used by the next request.
    ide.set_ai_key("default", Some("sk-synthetic-two".into()))
        .unwrap();
    let head = ask(&mut ide, &requests).unwrap();
    assert!(
        head.contains("authorization: bearer sk-synthetic-two"),
        "{head}"
    );

    // The key never reaches a file or the status.
    for entry in fs::read_dir(&config).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            let text = fs::read_to_string(&path).unwrap_or_default();
            assert!(!text.contains("sk-synthetic"), "{}", path.display());
        }
    }
    assert!(!format!("{:?}", ide.credential_status()).contains("sk-synthetic"));

    // Removed: requests stop again.
    ide.set_ai_key("default", None).unwrap();
    assert!(ide.ai_key_names().is_empty());
    assert!(ask(&mut ide, &requests).is_err());
    assert!(ide.set_ai_key("bad id!", Some("x".into())).is_err());
    assert!(ide.set_ai_key("default", Some("  ".into())).is_err());
}

#[test]
fn the_model_picker_offers_configured_models_only_and_saves_the_route() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        "[ai]\nenabled = true\n\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodels = [\"small\", \"big\"]\n\n[ai.providers.model_options.big]\ntools = true\n\n[ai.routes]\nchat = \"local/small\"\n",
    )
    .unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    let models = ide.ai_models().unwrap();
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].purposes, ["chat"]);
    assert!(models[1].purposes.is_empty());
    ide.set_ai_route("chat", "local", "big").unwrap();
    ide.set_ai_route("agent", "local", "big").unwrap();
    // Not configured, unknown purpose, or a model without tools for agents.
    assert!(ide.set_ai_route("chat", "local", "huge").is_err());
    assert!(ide.set_ai_route("chat", "other", "small").is_err());
    assert!(ide.set_ai_route("dream", "local", "small").is_err());
    let err = ide.set_ai_route("agent", "local", "small").unwrap_err();
    assert!(err.contains("tool"), "{err}");
    let models = ide.ai_models().unwrap();
    assert!(models[0].purposes.is_empty());
    assert_eq!(models[1].purposes, ["chat", "agent"]);
    // Saved: a new session reads the same routes.
    drop(ide);
    let ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    assert_eq!(ide.ai_models().unwrap()[1].purposes, ["chat", "agent"]);
}
