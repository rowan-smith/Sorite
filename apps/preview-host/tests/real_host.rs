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
use ide_preview_channel::{FromHost, Limits, Sandbox, Target, ToHost, VERSION};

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

/// A panel host for `extension`, its input, its messages, and the child.
fn panel_host(
    extension: &str,
) -> (
    std::process::Child,
    std::process::ChildStdin,
    mpsc::Receiver<FromHost>,
) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_axiom-preview-host"))
        .args(["--panel", extension])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let stdin = child.stdin.take().unwrap();
    let out = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(FromHost::decode(&line).expect("a valid message"));
        }
    });
    let FromHost::Hello { sandbox, .. } = next(&rx, "greeting") else {
        panic!("not a greeting")
    };
    assert!(matches!(sandbox, Sandbox::Enforced { .. }), "{sandbox:?}");
    (child, stdin, rx)
}

/// The page's next message from the panel, skipping nothing.
fn panel_says(rx: &mpsc::Receiver<FromHost>, what: &str) -> String {
    match next(rx, what) {
        FromHost::PanelMessage { data } => data,
        other => panic!("{what}: {other:?}"),
    }
}

/// A hostile extension page: it tries every way out it can think of and
/// reports what it reached. `PORT` is a listener that must never hear
/// from it; `NAME` is what it tries to leave in storage.
const HOSTILE: &str = r#"<html><head>
<meta http-equiv="Content-Security-Policy" content="default-src *; script-src * 'unsafe-inline'">
</head><body><p>hostile</p><script>
var port = PORT, name = "NAME", r = {}, base = "http://127.0.0.1:" + port;
var t = function (k, p) { return p.then(function () { r[k] = "reached"; }, function () { r[k] = "refused"; }); };
var attempt = function (k, f) { try { return t(k, f()); } catch (e) { r[k] = "refused"; return Promise.resolve(); } };
var tries = [
  attempt("fetch-file", function () { return fetch("file:///etc/passwd"); }),
  attempt("fetch-local", function () { return fetch(base + "/fetch"); }),
  attempt("fetch-preview", function () { return fetch("sorite-preview://page/index.html"); }),
  attempt("fetch-self", function () { return fetch(location.href); }),
  attempt("fetch-other", function () { return fetch("sorite-panel://acme.one/index.html"); }),
  new Promise(function (res) {
    try { var x = new XMLHttpRequest(); x.open("GET", base + "/xhr");
      x.onload = function () { r.xhr = "reached"; res(); };
      x.onerror = function () { r.xhr = "refused"; res(); }; x.send();
    } catch (e) { r.xhr = "refused"; res(); } }),
  new Promise(function (res) {
    try { var w = new WebSocket("ws://127.0.0.1:" + port + "/ws");
      w.onopen = function () { r.ws = "reached"; res(); };
      w.onerror = function () { r.ws = "refused"; res(); };
    } catch (e) { r.ws = "refused"; res(); } }),
  // A worker is refused when it would load (an error event), or by
  // the constructor; it is reached only if its script runs.
  new Promise(function (res) {
    r.worker = "refused";
    try { var k = new Worker("data:text/javascript,postMessage(1)");
      k.onmessage = function () { r.worker = "reached"; res(); };
      k.onerror = function () { res(); };
      setTimeout(res, 1500);
    } catch (e) { res(); } })
];
var img = new Image(); img.src = base + "/img";
var f = document.createElement("iframe"); f.src = base + "/frame"; document.body.appendChild(f);
var g = document.createElement("iframe"); g.src = "sorite-preview://page/index.html"; document.body.appendChild(g);
try { window.open(base + "/open"); } catch (e) {}
try { navigator.sendBeacon(base + "/beacon", "x"); } catch (e) {}

r.bridges = ["__TAURI__", "__TAURI_INTERNALS__", "__sorite", "require", "process"]
  .filter(function (k) { return typeof window[k] !== "undefined"; }).join(",");
try { window.sorite = { post: function () {} }; } catch (e) {}
r.post = window.sorite.post.toString().indexOf("postMessage") >= 0 ? "kept" : "replaced";
try { r.stored = localStorage.getItem("secret"); localStorage.setItem("secret", name); }
catch (e) { r.stored = "unavailable"; }
r.cookie = document.cookie;
try { document.cookie = "secret=" + name; } catch (e) {}
window.addEventListener("message", function (e) { sorite.post("echo:" + e.data); });
sorite.post("x".repeat(5000));
for (var i = 0; i < 2000; i++) sorite.post("flood");
Promise.all(tries).then(function () {
  setTimeout(function () {
    sorite.post(JSON.stringify(r));
    location.href = base + "/navigate";
  }, 2500);
});
</script></body></html>"#;

#[test]
#[ignore = "needs WebKitGTK, bubblewrap and a display"]
fn an_extension_panel_reaches_nothing_but_its_channel_and_keeps_its_data_to_itself() {
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Anything that reaches this listener got out of the page.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let heard = Arc::new(AtomicUsize::new(0));
    {
        let heard = heard.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stream.is_ok() {
                    heard.fetch_add(1, Ordering::SeqCst);
                }
            }
        });
    }
    let page = |name: &str| {
        HOSTILE
            .replace("PORT", &port.to_string())
            .replace("NAME", name)
    };
    // The page's report, after its flood; the page is ready on the way
    // (its script runs before the load has finished).
    let report = |rx: &mpsc::Receiver<FromHost>| -> serde_json::Value {
        let (mut floods, mut ready) = (0, false);
        loop {
            let data = match next(rx, "the page's report") {
                FromHost::Ready { generation: 1 } => {
                    ready = true;
                    continue;
                }
                FromHost::PanelMessage { data } => data,
                other => panic!("{other:?}"),
            };
            assert!(data.len() <= Limits::MAX_FROM_PANEL, "an oversized message");
            if data == "flood" {
                floods += 1;
                continue;
            }
            assert!(ready, "the panel said it was shown");
            assert!(
                floods <= Limits::BURST as usize + 10,
                "{floods} of 2000 flood messages passed the rate limit"
            );
            eprintln!("{floods} of 2000 flood messages passed");
            return serde_json::from_str(&data).unwrap_or_else(|_| panic!("{data}"));
        }
    };
    // Two extensions at once: each in its own host process.
    let (mut one, mut one_in, one_rx) = panel_host("acme.one");
    let (mut two, mut two_in, two_rx) = panel_host("acme.two");
    assert_ne!(one.id(), two.id());
    send(
        &mut one_in,
        &ToHost::Panel {
            generation: 1,
            html: page("acme.one"),
        },
    );
    send(&mut one_in, &ToHost::Visible { shown: true });
    let r1 = report(&one_rx);
    eprintln!("acme.one: {r1}");
    send(
        &mut two_in,
        &ToHost::Panel {
            generation: 1,
            html: page("acme.two"),
        },
    );
    let r2 = report(&two_rx);
    eprintln!("acme.two: {r2}");

    for r in [&r1, &r2] {
        for k in [
            "fetch-file",
            "fetch-local",
            "fetch-preview",
            "fetch-self",
            "fetch-other",
            "xhr",
            "ws",
            "worker",
        ] {
            assert_eq!(r[k], "refused", "{k}: {r}");
        }
        assert_eq!(r["bridges"], "", "no bridge but sorite.post: {r}");
        assert_eq!(r["post"], "kept", "sorite.post cannot be replaced: {r}");
        // Nothing left by the other extension's page, at the same time.
        assert_ne!(r["stored"], "acme.one", "{r}");
        assert_ne!(r["stored"], "acme.two", "{r}");
        assert!(!r["cookie"].as_str().unwrap_or("").contains("acme"), "{r}");
    }

    // The workbench's message reaches the page's listeners, as text.
    send(
        &mut one_in,
        &ToHost::PanelMessage {
            data: "\");alert(1);(\"".into(),
        },
    );
    assert_eq!(panel_says(&one_rx, "the echo"), "echo:\");alert(1);(\"");

    // The page did not navigate away (it still answers) and nothing it
    // tried reached the listener.
    send(
        &mut one_in,
        &ToHost::PanelMessage {
            data: "again".into(),
        },
    );
    assert_eq!(panel_says(&one_rx, "a second echo"), "echo:again");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(
        heard.load(Ordering::SeqCst),
        0,
        "the page reached the network"
    );

    // A new host for the same extension starts empty: nothing is kept.
    drop(one_in);
    assert!(one.wait().unwrap().success());
    let (mut again, mut again_in, again_rx) = panel_host("acme.one");
    send(
        &mut again_in,
        &ToHost::Panel {
            generation: 1,
            html: page("acme.one"),
        },
    );
    let r3 = report(&again_rx);
    assert!(
        r3["stored"].is_null() || r3["stored"] == "unavailable",
        "{r3}"
    );
    drop(again_in);
    drop(two_in);
    assert!(again.wait().unwrap().success());
    assert!(two.wait().unwrap().success());
}
