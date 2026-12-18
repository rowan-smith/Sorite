//! AI budgets (Phase 3 036, owner review): set through the settings
//! catalogue and enforced by the host before anything is sent, never only
//! shown by a frontend. Loopback fixture only.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use ide_core::ai::registry::Purpose;
use ide_core::config::{AiBudgetSettings, ConfigPaths};
use ide_core::settings_catalogue::SettingScope;
use ide_core::{Ide, IdeOptions};
use serde_json::json;

const APP: SettingScope = SettingScope::Application;

/// Answers each request with a short stream that reports usage.
fn serve() -> (String, mpsc::Receiver<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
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
            if tx.send(()).is_err() {
                return;
            }
            let response = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n\
                 data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"ok\"}}]}\n\n\
                 data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":100,\"completion_tokens\":7}}\n\n\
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

fn ask(ide: &mut Ide, requests: &mpsc::Receiver<()>) -> Result<(), String> {
    let id = ide.with_ai(|ai, ide| ai.ask(ide, None, Purpose::Chat, "hello"))?;
    ide.with_ai(|ai, ide| ai.send(ide, id))?;
    requests
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| "nothing reached the fixture".to_owned())?;
    wait(ide, "the answer", |ide| ide.ai().idle());
    Ok(())
}

#[test]
fn the_session_token_budget_is_enforced_by_the_host() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(&root).unwrap();
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    let (url, requests) = serve();
    fs::write(
        config.join("settings.toml"),
        format!("[ai]\nenabled = true\nbase_url = \"{url}\"\nmodel = \"m\"\n"),
    )
    .unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&config)));
    ide.open_workspace(&root).unwrap();

    // No limit: the request goes, and the reported usage is counted.
    ask(&mut ide, &requests).unwrap();
    let spent = ide.ai().token_budget().unwrap();
    assert_eq!((spent.limit, spent.spent), (None, 107), "actual usage");

    // A limit set through the catalogue applies to the next request.
    ide.set_setting("ai.budgets.session_tokens", &APP, json!(120))
        .unwrap();
    let refused = ask(&mut ide, &requests).unwrap_err();
    assert!(refused.contains("budget of 120 tokens"), "{refused}");
    assert!(requests.try_recv().is_err(), "nothing was sent");
    assert_eq!(ide.ai().token_budget().unwrap().spent, 107);

    // Out of range is refused by the catalogue, not clamped silently.
    assert!(
        ide.set_setting("ai.budgets.context_items", &APP, json!(0))
            .is_err()
    );

    // Removing the limit lets requests through again.
    ide.reset_setting("ai.budgets.session_tokens", &APP)
        .unwrap();
    ask(&mut ide, &requests).unwrap();
    assert_eq!(ide.ai().token_budget().unwrap().spent, 214);
}

#[test]
fn budgets_only_ever_lower_the_built_in_limits() {
    let defaults = ide_core::ai::agent::AgentLimits::default();
    let budgets = AiBudgetSettings::default();
    assert_eq!(budgets.cap_agent(defaults), defaults);
    let tight = AiBudgetSettings {
        agent_tokens: 5_000,
        agent_tool_calls: 3,
        agent_minutes: 1,
        agent_cost: 0.25,
        ..AiBudgetSettings::default()
    };
    let capped = tight.cap_agent(defaults);
    assert_eq!(capped.max_tokens, 5_000);
    assert_eq!(capped.max_tool_calls, 3);
    assert_eq!(capped.max_wall, Duration::from_secs(60));
    assert_eq!(capped.max_cost_micros, Some(250_000));
    assert_eq!(capped.max_iterations, defaults.max_iterations);
    // Raising a budget above the built-in limit does not raise it.
    let loose = AiBudgetSettings {
        agent_tokens: 2_000_000,
        agent_tool_calls: 200,
        agent_cost: 1_000.0,
        ..AiBudgetSettings::default()
    };
    assert_eq!(loose.cap_agent(defaults), defaults);
    let context = tight.context();
    assert_eq!((context.max_tokens, context.max_items), (24_000, 16));
    let odd = AiBudgetSettings {
        context_tokens: 1,
        context_items: 10_000,
        ..AiBudgetSettings::default()
    }
    .context();
    assert_eq!((odd.max_tokens, odd.max_items), (1_000, 64), "clamped");
}

#[test]
fn a_budget_set_before_ai_is_set_up_keeps_ai_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path())));
    ide.set_setting("ai.budgets.agent_minutes", &APP, json!(5))
        .unwrap();
    let ai = ide.settings().ai.clone().unwrap();
    assert!(!ai.enabled, "writing a budget never turns AI on");
    assert_eq!(ai.budgets.agent_minutes, 5);
    let saved = fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(saved.contains("agent_minutes = 5"), "{saved}");
}
