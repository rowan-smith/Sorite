//! PF-012: the one outbound client against hostile local servers, its
//! log, and the rule that no other code makes requests.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_process::outbound::{self, OutboundError, Purpose, Request, Timeouts};

/// A one-connection-per-answer server; returns the request heads it saw.
fn serve(answers: Vec<Vec<u8>>, stall: Duration) -> (u16, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for answer in answers {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) <= 2 {
                    break;
                }
                head.push_str(&line);
            }
            // Read the body before answering: closing a socket with unread
            // data makes Windows reset the connection while the client is
            // still writing (os error 10054).
            let length = head
                .lines()
                .find_map(|l| {
                    let (name, value) = l.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            seen.push(head);
            let _ = stream.write_all(&answer);
            let _ = stream.flush();
            std::thread::sleep(stall);
        }
        seen
    });
    (port, handle)
}

fn get(url: &str) -> Request {
    Request::get(Purpose::SchemaDownload, "test", url)
        .loopback_http(true)
        .timeouts(Timeouts {
            connect: Some(Duration::from_secs(5)),
            response: Some(Duration::from_secs(5)),
            per_read: Some(Duration::from_millis(300)),
            ..Timeouts::default()
        })
}

#[test]
fn a_redirect_to_another_host_carries_no_credentials() {
    let (port, server) = serve(
        vec![
            format!(
                "HTTP/1.1 302 Found\r\nLocation: http://localhost:{0}/b\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                0
            )
            .into_bytes(),
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_vec(),
        ],
        Duration::ZERO,
    );
    let first = get(&format!("http://127.0.0.1:{port}/a"))
        .header("Authorization", "Bearer sekrit-value")
        .header("x-api-key", "sekrit-value");
    let response = outbound::prepare(first.clone())
        .unwrap()
        .send(None)
        .unwrap();
    assert_eq!(response.status(), 302, "redirects are never followed");
    let location = response
        .location()
        .unwrap()
        .replace(":0/", &format!(":{port}/"));
    drop(response);
    let next = first.redirected(&location);
    let mut body = String::new();
    outbound::prepare(next)
        .unwrap()
        .send(None)
        .unwrap()
        .into_reader()
        .read_to_string(&mut body)
        .unwrap();
    assert_eq!(body, "ok");
    let seen = server.join().unwrap();
    assert!(seen[0].contains("sekrit-value"), "same host: sent");
    assert!(
        !seen[1].to_ascii_lowercase().contains("sekrit"),
        "another host: dropped: {}",
        seen[1]
    );
    assert!(
        seen.iter()
            .all(|h| !h.to_ascii_lowercase().contains("cookie"))
    );
}

#[test]
fn a_stalled_body_times_out() {
    let (port, server) = serve(
        vec![b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\npartial".to_vec()],
        Duration::from_secs(2),
    );
    let started = Instant::now();
    let response = outbound::prepare(get(&format!("http://127.0.0.1:{port}/slow")))
        .unwrap()
        .send(None)
        .unwrap();
    let mut body = Vec::new();
    let err = response.into_reader().read_to_end(&mut body).unwrap_err();
    assert!(started.elapsed() < Duration::from_millis(1800), "{err}");
    server.join().unwrap();
}

#[test]
fn an_oversized_body_is_cut_by_the_reader_limit() {
    let big = vec![b'x'; 64 * 1024];
    let mut answer = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        big.len()
    )
    .into_bytes();
    answer.extend_from_slice(&big);
    let (port, server) = serve(vec![answer], Duration::ZERO);
    let response = outbound::prepare(get(&format!("http://127.0.0.1:{port}/big")))
        .unwrap()
        .send(None)
        .unwrap();
    assert_eq!(response.content_length(), Some(64 * 1024));
    let mut body = Vec::new();
    response
        .into_reader()
        .take(1000)
        .read_to_end(&mut body)
        .unwrap();
    assert_eq!(body.len(), 1000);
    server.join().unwrap();
}

#[test]
fn tls_to_a_server_without_a_valid_certificate_fails() {
    // A plain-HTTP server spoken to over TLS: the handshake cannot
    // succeed, and nothing falls back to plain HTTP.
    let (port, server) = serve(
        vec![b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec()],
        Duration::ZERO,
    );
    let err = outbound::prepare(get(&format!("https://localhost:{port}/x")))
        .unwrap()
        .send(None)
        .unwrap_err();
    assert!(
        matches!(err, OutboundError::Network(_) | OutboundError::Offline(_)),
        "{err:?}"
    );
    drop(server);
}

#[test]
fn plain_http_needs_a_loopback_host_and_permission() {
    let refused = |r: Request| matches!(outbound::prepare(r), Err(OutboundError::Refused(_)));
    assert!(refused(Request::get(
        Purpose::AiProvider,
        "t",
        "http://127.0.0.1:9/x"
    )));
    assert!(refused(
        Request::get(Purpose::AiProvider, "t", "http://example.com/x").loopback_http(true)
    ));
    assert!(refused(Request::get(
        Purpose::AiProvider,
        "t",
        "https://u:p@example.com/x"
    )));
    assert!(refused(
        Request::get(Purpose::SchemaDownload, "t", "https://10.0.0.1/x").public_only(true)
    ));
}

#[test]
fn requests_are_logged_without_bodies_or_credentials() {
    let (port, server) = serve(
        vec![b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello".to_vec()],
        Duration::ZERO,
    );
    let mut body = String::new();
    outbound::prepare(
        Request::post(
            Purpose::AiProvider,
            "log-test",
            &format!("http://127.0.0.1:{port}/p"),
        )
        .loopback_http(true)
        .header("Authorization", "Bearer log-secret"),
    )
    .unwrap()
    .send(Some(b"request body"))
    .unwrap()
    .into_reader()
    .read_to_string(&mut body)
    .unwrap();
    server.join().unwrap();
    let _ = outbound::prepare(Request::get(
        Purpose::AiProvider,
        "log-test",
        "https://user:pw@example.com/x",
    ));
    let entries: Vec<_> = outbound::log()
        .into_iter()
        .filter(|e| e.caller == "log-test")
        .collect();
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert_eq!(entries[0].host, "127.0.0.1");
    assert_eq!(entries[0].purpose, Purpose::AiProvider);
    assert_eq!((entries[0].bytes_sent, entries[0].bytes_received), (12, 5));
    assert_eq!(entries[0].outcome, "HTTP 200");
    assert_eq!(entries[1].host, "example.com");
    assert!(entries[1].outcome.starts_with("refused"));
    let text = format!("{entries:?}");
    for leak in ["log-secret", "request body", "hello", "pw@", "user"] {
        assert!(!text.contains(leak), "{leak}: {text}");
    }
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .to_path_buf()
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if !matches!(name.as_ref(), "target" | "node_modules" | ".git" | "dist") {
                rust_files(&path, out);
            }
        } else if name.ends_with(".rs") || name == "Cargo.toml" {
            out.push(path);
        }
    }
}

/// No code outside the outbound module builds an HTTP client or depends
/// on one.
#[test]
fn no_request_bypasses_the_module() {
    let root = workspace();
    let module = root.join("crates/ide-process/src/outbound.rs");
    let own_manifest = root.join("crates/ide-process/Cargo.toml");
    let mut files = Vec::new();
    for dir in [
        "crates",
        "apps/desktop-web/session-host",
        "apps/desktop-web/src-tauri/src",
        "tools",
    ] {
        rust_files(&root.join(dir), &mut files);
    }
    assert!(files.len() > 100, "found the sources: {}", files.len());
    let mut offenders = Vec::new();
    for file in files {
        if file == module || file == own_manifest || file.ends_with("tests/outbound.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let manifest = file.ends_with("Cargo.toml");
        let hit = if manifest {
            text.lines().any(|l| {
                let l = l.trim_start();
                [
                    "ureq",
                    "reqwest",
                    "hyper",
                    "isahc",
                    "attohttpc",
                    "minreq",
                    "curl",
                    "surf",
                ]
                .iter()
                .any(|c| l.starts_with(&format!("{c} ")) || l.starts_with(&format!("{c}.")))
            })
        } else {
            [
                "ureq::",
                "reqwest::",
                "hyper::",
                "isahc::",
                "attohttpc::",
                "minreq::",
            ]
            .iter()
            .any(|c| text.contains(c))
        };
        if hit {
            offenders.push(file.strip_prefix(&root).unwrap().display().to_string());
        }
    }
    assert!(
        offenders.is_empty(),
        "HTTP clients outside the outbound module: {offenders:?}"
    );
}
