//! A preview host without a browser engine, for the workbench's tests:
//! it speaks the preview channel and misbehaves on request.
//!
//! `ide-fake-preview-host MODE LOG` where MODE is one of
//! `ok`, `refuse`, `wrong-version`, `crash-on-show`, `hang` (never shows
//! a page), `hang-after-ready` (shows the first page, then answers
//! nothing), `slow-start:<ms>` (busy for that long before its first page,
//! answering nothing meanwhile, as a host creating its engine), `oversize`,
//! `flood`, `click:<src>`, `link:<dest>`, `escape`; every message received
//! is appended to LOG as its `t` tag, one per line. Further arguments
//! (`--panel <extension>`) are ignored; a panel's page echoes each
//! message as `echo:<data>`.

use std::io::Write;

use ide_preview_channel::{FromHost, Limits, Sandbox, ToHost, VERSION, read_line};

fn say(m: &FromHost) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(m.encode().as_bytes());
    let _ = out.flush();
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_else(|| "ok".into());
    let log = args.next();
    let enforced = Sandbox::Enforced { how: "fake".into() };
    match mode.as_str() {
        "refuse" => say(&FromHost::Hello {
            version: VERSION,
            sandbox: Sandbox::Refused {
                reason: "bubblewrap is not installed (fake).".into(),
            },
        }),
        "wrong-version" => say(&FromHost::Hello {
            version: VERSION + 1,
            sandbox: enforced,
        }),
        _ => say(&FromHost::Hello {
            version: VERSION,
            sandbox: enforced,
        }),
    }
    match mode.as_str() {
        "oversize" => {
            println!("{}", "x".repeat(Limits::MAX_FROM_HOST_LINE + 10));
        }
        "flood" => {
            for _ in 0..10_000 {
                say(&FromHost::Clicked { src: 0 });
            }
        }
        _ => {}
    }
    let mut shown_once = false;
    let mut first_page = true;
    let mut stdin = std::io::stdin().lock();
    while let Ok(Some(line)) = read_line(&mut stdin, Limits::MAX_TO_HOST_LINE) {
        let Ok(message) = ToHost::decode(&line) else {
            std::process::exit(2)
        };
        if let Some(log) = &log {
            let tag = line
                .split("\"t\":\"")
                .nth(1)
                .and_then(|r| r.split('"').next())
                .unwrap_or("?");
            let detail = match &message {
                ToHost::Visible { shown } => format!(" {shown}"),
                ToHost::Show { generation, .. } | ToHost::Panel { generation, .. } => {
                    format!(" {generation}")
                }
                _ => String::new(),
            };
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log)
            {
                let _ = writeln!(f, "{tag}{detail}");
            }
        }
        if mode == "hang" || (mode == "hang-after-ready" && shown_once) {
            continue;
        }
        if matches!(message, ToHost::Show { .. }) {
            shown_once = true;
        }
        match message {
            ToHost::Show { generation, .. } => {
                if mode == "crash-on-show" {
                    std::process::exit(3);
                }
                if let Some(ms) = mode.strip_prefix("slow-start:")
                    && generation_is_first(&mut first_page)
                {
                    std::thread::sleep(std::time::Duration::from_millis(ms.parse().unwrap_or(0)));
                }
                say(&FromHost::Ready { generation });
                if let Some(src) = mode.strip_prefix("click:") {
                    say(&FromHost::Clicked {
                        src: src.parse().unwrap_or(0),
                    });
                } else if let Some(dest) = mode.strip_prefix("link:") {
                    say(&FromHost::Link { dest: dest.into() });
                } else if mode == "escape" {
                    say(&FromHost::FocusReturn);
                }
            }
            ToHost::Ping { n } => say(&FromHost::Pong { n }),
            // A panel: ready, and its page echoes what it is told.
            ToHost::Panel { generation, .. } => say(&FromHost::Ready { generation }),
            ToHost::PanelMessage { data } => say(&FromHost::PanelMessage {
                data: format!("echo:{data}"),
            }),
            _ => {}
        }
    }
}

/// True once: for the first page.
fn generation_is_first(first: &mut bool) -> bool {
    std::mem::replace(first, false)
}
