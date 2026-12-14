//! The real preview host with WebKitGTK, under a display (Xvfb in CI).
//! Opt-in (`cargo test -- --ignored`): it needs WebKitGTK, bubblewrap,
//! xdg-dbus-proxy and a display. Run it as an unprivileged user: it
//! asserts that the page's web process runs in its own namespaces.
#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ide_preview_channel::page::Theme;
use ide_preview_channel::{FromHost, Sandbox, Target, ToHost, VERSION};

fn send(stdin: &mut impl Write, m: &ToHost) {
    stdin.write_all(m.encode().unwrap().as_bytes()).unwrap();
    stdin.flush().unwrap();
}

fn next(rx: &mpsc::Receiver<FromHost>, what: &str) -> FromHost {
    rx.recv_timeout(Duration::from_secs(30))
        .unwrap_or_else(|_| panic!("no {what}"))
}

/// Processes whose parent chain reaches `root`.
fn descendants(root: u32) -> Vec<(u32, String)> {
    let mut all = Vec::new();
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            continue;
        };
        let (Some(open), Some(close)) = (stat.find('('), stat.rfind(')')) else {
            continue;
        };
        let comm = stat[open + 1..close].to_owned();
        let ppid: u32 = stat[close + 2..]
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        all.push((pid, ppid, comm));
    }
    let mut inside = vec![root];
    let mut grew = true;
    while grew {
        grew = false;
        for (pid, ppid, _) in &all {
            if inside.contains(ppid) && !inside.contains(pid) {
                inside.push(*pid);
                grew = true;
            }
        }
    }
    all.into_iter()
        .filter(|(p, _, _)| *p != root && inside.contains(p))
        .map(|(p, _, c)| (p, c))
        .collect()
}

#[test]
#[ignore = "needs WebKitGTK, bubblewrap and a display"]
fn the_real_host_sandboxes_the_page_serves_only_it_and_ends_with_its_input() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_axiom-preview-host"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let out = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(FromHost::decode(&line).expect("a valid message"));
        }
    });
    let FromHost::Hello { version, sandbox } = next(&rx, "greeting") else {
        panic!("not a greeting")
    };
    assert_eq!(version, VERSION);
    assert!(matches!(sandbox, Sandbox::Enforced { .. }), "{sandbox:?}");

    // A page that tries to escape: a script, a remote image, a form, a
    // frame, a meta refresh. The content policy refuses each one, and
    // navigation never leaves the page.
    let html = "<h1 id=\"top\" data-src=\"0\">Title</h1>\
        <p data-src=\"8\">text <a data-href=\"docs/a.md\">a</a></p>\
        <script>window.ipc.postMessage('link:from-a-page-script')</script>\
        <img src=\"https://example.com/x.png\"><iframe src=\"https://example.com\"></iframe>\
        <meta http-equiv=\"refresh\" content=\"0;url=https://example.com\">";
    let opened = Instant::now();
    send(
        &mut stdin,
        &ToHost::Place {
            parent: None,
            x: 0,
            y: 0,
            width: 640,
            height: 480,
        },
    );
    send(&mut stdin, &ToHost::Visible { shown: true });
    send(
        &mut stdin,
        &ToHost::Show {
            generation: 1,
            html: html.into(),
            theme: Theme::plain(),
            reveal: Some(8),
        },
    );
    assert_eq!(next(&rx, "ready"), FromHost::Ready { generation: 1 });
    eprintln!("first page shown in {:?}", opened.elapsed());
    send(&mut stdin, &ToHost::Ping { n: 3 });
    assert_eq!(
        next(&rx, "pong"),
        FromHost::Pong { n: 3 },
        "the page's script did not run"
    );
    send(
        &mut stdin,
        &ToHost::Reveal {
            target: Target::Anchor {
                id: "nowhere".into(),
            },
        },
    );
    assert_eq!(
        next(&rx, "missing anchor"),
        FromHost::NoAnchor {
            id: "nowhere".into()
        }
    );
    // A new body replaces the old one in place.
    send(
        &mut stdin,
        &ToHost::Show {
            generation: 2,
            html: "<p data-src=\"0\">new</p>".into(),
            theme: Theme::plain(),
            reveal: None,
        },
    );
    assert_eq!(next(&rx, "second ready"), FromHost::Ready { generation: 2 });

    // The web process runs in its own PID, network and mount namespaces
    // (and user namespace when not root), under seccomp with no new
    // privileges: the same check as the WebView build's sandbox_check.py.
    let web: Vec<_> = descendants(child.id())
        .into_iter()
        .filter(|(_, c)| c.starts_with("WebKitWebProces"))
        .collect();
    assert!(
        !web.is_empty(),
        "a web process: {:?}",
        descendants(child.id())
    );
    let root = std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .any(|l| l.starts_with("Uid:") && l.split_whitespace().nth(2) == Some("0"));
    let mut need = vec!["pid", "net", "mnt"];
    if !root {
        need.push("user");
    }
    for (pid, comm) in &web {
        for ns in &need {
            let ours = std::fs::read_link(format!("/proc/self/ns/{ns}")).unwrap();
            let theirs = std::fs::read_link(format!("/proc/{pid}/ns/{ns}")).unwrap();
            assert_ne!(theirs, ours, "{comm} ({pid}) shares the {ns} namespace");
        }
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
        let field = |name: &str| {
            status
                .lines()
                .find_map(|l| l.strip_prefix(name))
                .map(str::trim)
                .unwrap_or("")
                .to_owned()
        };
        assert_eq!(
            field("Seccomp:"),
            "2",
            "{comm} ({pid}) runs without a seccomp filter"
        );
        assert_eq!(
            field("NoNewPrivs:"),
            "1",
            "{comm} ({pid}) may gain privileges"
        );
    }

    // Closing its input ends it, quickly, with its web processes.
    drop(stdin);
    let asked = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(
            asked.elapsed() < Duration::from_secs(5),
            "the host did not end"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success(), "{status}");
    eprintln!("ended in {:?}", asked.elapsed());
    std::thread::sleep(Duration::from_secs(3));
    for (pid, comm) in web {
        assert!(
            std::fs::metadata(format!("/proc/{pid}")).is_err(),
            "{comm} ({pid}) outlived the host"
        );
    }
}
