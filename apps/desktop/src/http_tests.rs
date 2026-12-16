//! The HTTP Requests tool window (Phase 3 034): reads nothing while
//! hidden; shown beside an `.http` file it lists the file's requests,
//! sends one only when Send is pressed, and shows the response; every
//! control is named.

use std::io::{Read, Write};
use std::net::TcpListener;

use egui_kittest::kittest::{NodeT, Queryable};
use ide_core::http_client::HttpState;

use super::kit::{Workspace, assert_every_control_named, frames, wait_until};

/// A loopback server answering one request with a small JSON body; the
/// request it got comes back on the channel.
fn serve_once() -> (u16, std::sync::mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 1024];
        while !got.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
        }
        let body = "{\"ok\":true}";
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = tx.send(String::from_utf8_lossy(&got).into_owned());
    });
    (port, rx)
}

#[test]
fn the_http_window_sends_only_when_asked_and_shows_the_response() {
    let (port, got) = serve_once();
    let ws = Workspace::new().file(
        "api.http",
        &format!("### Ping\nGET http://127.0.0.1:{port}/ping\nAccept: application/json\n"),
    );
    let mut h = ws.open();
    wait_until(&mut h, "the folder to open", |app| {
        app.ide.workspace().is_some()
    });
    let path = ws.path("api.http");
    h.state_mut().open_file(&path);
    wait_until(&mut h, "api.http to open", |app| {
        app.active()
            .and_then(|d| app.ide.document(d))
            .is_some_and(|d| d.path == path)
    });
    frames(&mut h, 3);
    assert!(!h.state().shell_view_shown("http"), "hidden by default");
    assert_eq!(h.state().http.reads, 0, "a hidden window reads nothing");

    h.state_mut().show_view("http");
    wait_until(&mut h, "the file's requests", |app| {
        app.http
            .file
            .as_ref()
            .is_some_and(|(_, f)| f.requests.len() == 1)
    });
    frames(&mut h, 3);
    assert!(
        h.state().ide.http_history().is_empty(),
        "listing sends nothing"
    );
    assert!(
        h.query_by_label(&format!("Ping · GET http://127.0.0.1:{port}/ping"))
            .is_some()
    );
    assert_every_control_named(h.root().accesskit_node());

    // Preview: what it would send, and still nothing sent.
    h.query_by_label_contains("Preview Ping").unwrap().click();
    frames(&mut h, 3);
    assert!(matches!(h.state().http.preview, Some(Ok(_))));
    h.query_by_label("Headers (1)").unwrap().click();
    frames(&mut h, 3);
    assert!(h.query_by_label("Accept: application/json").is_some());
    assert!(h.state().ide.http_history().is_empty());

    h.query_by_label("Send").unwrap().click();
    wait_until(&mut h, "the response", |app| {
        app.ide
            .http_history()
            .last()
            .is_some_and(|e| e.state == HttpState::Done)
    });
    frames(&mut h, 4);
    let request = got.recv().unwrap();
    assert!(request.starts_with("GET /ping HTTP/1.1"), "{request}");
    assert!(
        h.query_all_by_label_contains("200 OK").count() >= 2,
        "history row and status"
    );
    assert!(h.query_by_label_contains("\"ok\": true").is_some());
    assert_every_control_named(h.root().accesskit_node());
}
