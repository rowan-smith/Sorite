//! Sending against a local HTTP fixture (Phase 3 034 acceptance): GET,
//! POST, error, redirect (same origin, other origin, loops), large and
//! stalled bodies, cancellation, timeouts and credential redaction.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ide_http::body::{BodyKind, view};
use ide_http::env::{Environment, Variable};
use ide_http::resolve::{Context, MASK};
use ide_http::send::{Cancel, MAX_REDIRECTS, MAX_RESPONSE_BYTES, Outcome, ResponseData};
use ide_http::{parse, resolve, send};

/// What the fixture saw: (path, authorization header).
type Seen = Arc<Mutex<Vec<(String, Option<String>)>>>;

struct Fixture {
    port: u16,
    seen: Seen,
}

fn respond(mut stream: TcpStream, seen: Seen, port: u16) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let path = parts.next().unwrap_or("").to_owned();
    let mut length = 0usize;
    let mut auth = None;
    let mut headers = String::new();
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
            break;
        }
        let (k, v) = h.trim_end().split_once(':').unwrap();
        let (k, v) = (k.to_ascii_lowercase(), v.trim().to_owned());
        if k == "content-length" {
            length = v.parse().unwrap();
        }
        if k == "authorization" {
            auth = Some(v.clone());
        }
        headers.push_str(&format!("{k}: {v}\n"));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    seen.lock().unwrap().push((path.clone(), auth));
    let reply = |stream: &mut TcpStream, status: &str, extra: &str, body: &[u8]| {
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(body);
    };
    match path.split('?').next().unwrap_or("") {
        "/get" => reply(
            &mut stream,
            "200 OK",
            "Content-Type: application/json\r\nSet-Cookie: session=abc\r\n",
            format!(r#"{{"method":"{method}","headers":{:?}}}"#, headers).as_bytes(),
        ),
        "/post" => reply(
            &mut stream,
            "201 Created",
            "Content-Type: text/plain\r\n",
            &body,
        ),
        "/error" => reply(
            &mut stream,
            "500 Internal Server Error",
            "Content-Type: text/plain\r\n",
            b"it broke",
        ),
        "/redirect" => reply(&mut stream, "302 Found", "Location: /get\r\n", b""),
        "/see-other" => reply(&mut stream, "303 See Other", "Location: /get\r\n", b""),
        "/away" => reply(
            &mut stream,
            "302 Found",
            &format!("Location: http://localhost:{port}/get\r\n"),
            b"",
        ),
        "/loop" => reply(&mut stream, "302 Found", "Location: /loop\r\n", b""),
        "/large" => {
            let body = vec![b'x'; MAX_RESPONSE_BYTES + 1024 * 1024];
            reply(&mut stream, "200 OK", "Content-Type: text/plain\r\n", &body);
        }
        "/stall" => {
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\npartial",
            );
            std::thread::sleep(Duration::from_secs(20));
        }
        _ => reply(&mut stream, "404 Not Found", "", b""),
    }
}

fn fixture() -> Fixture {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let s = Arc::clone(&seen);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let s = Arc::clone(&s);
            std::thread::spawn(move || respond(stream, s, port));
        }
    });
    Fixture { port, seen }
}

const SECRET: &str = "tok-0123456789";

fn environment(port: u16) -> Environment {
    Environment {
        name: "local".into(),
        variables: vec![
            Variable {
                name: "base".into(),
                value: format!("http://127.0.0.1:{port}"),
                secret: false,
            },
            Variable {
                name: "token".into(),
                value: SECRET.into(),
                secret: true,
            },
        ],
        providers: vec![],
    }
}

fn run(f: &Fixture, text: &str, cancel: &Cancel) -> ide_http::Exchange {
    let file = parse(text);
    let env = environment(f.port);
    let request = resolve(
        &file.requests[0],
        Context {
            file: &file.variables,
            environment: Some(&env),
        },
    )
    .unwrap();
    send(&request, cancel)
}

fn response(exchange: &ide_http::Exchange) -> &ResponseData {
    match &exchange.outcome {
        Outcome::Response(r) => r,
        other => panic!("expected a response, got {other:?}"),
    }
}

#[test]
fn get_shows_status_headers_json_and_masks_credentials_everywhere() {
    let f = fixture();
    let x = run(
        &f,
        "GET {{base}}/get?key={{token}}\nAuthorization: Bearer {{token}}\nX-Trace: {{token}}\n",
        &Cancel::default(),
    );
    let r = response(&x);
    assert_eq!(r.status, 200);
    // The server got the real value...
    assert_eq!(
        f.seen.lock().unwrap()[0].1.as_deref(),
        Some(format!("Bearer {SECRET}").as_str())
    );
    // ...but nothing shown or kept holds it.
    let everything = format!("{x:?}");
    assert!(!everything.contains(SECRET), "{everything}");
    assert!(x.sent.url.ends_with(&format!("key={MASK}")));
    assert_eq!(x.sent.headers[0].1, format!("Bearer {MASK}"));
    assert_eq!(r.header("set-cookie"), Some(MASK));
    let shown = view(r);
    assert_eq!(shown.kind, BodyKind::Json);
    assert!(
        shown.text.contains(MASK),
        "the echoed secret is masked: {}",
        shown.text
    );
    assert!(r.headers_after <= x.elapsed);
}

#[test]
fn post_error_and_large_bodies() {
    let f = fixture();
    let x = run(
        &f,
        "POST {{base}}/post\nContent-Type: text/plain\n\nhello {{token}}\n",
        &Cancel::default(),
    );
    let r = response(&x);
    assert_eq!(r.status, 201);
    assert_eq!(r.body, format!("hello {MASK}").as_bytes());
    assert_eq!(
        x.sent.body.as_deref(),
        Some(format!("hello {MASK}").as_str())
    );
    assert_eq!(x.sent.body_bytes, "hello ".len() + SECRET.len());

    let x = run(&f, "GET {{base}}/error\n", &Cancel::default());
    let r = response(&x);
    assert_eq!((r.status, r.body.as_slice()), (500, &b"it broke"[..]));

    let x = run(&f, "GET {{base}}/large\n", &Cancel::default());
    let r = response(&x);
    assert!(r.truncated);
    assert_eq!(r.body.len(), MAX_RESPONSE_BYTES);
}

#[test]
fn redirects_follow_only_the_same_origin() {
    let f = fixture();
    let x = run(
        &f,
        "GET {{base}}/redirect\nAuthorization: Bearer {{token}}\n",
        &Cancel::default(),
    );
    let r = response(&x);
    assert_eq!(r.status, 200);
    assert_eq!(r.redirects.len(), 1);
    assert_eq!(r.redirects[0].status, 302);

    let x = run(&f, "POST {{base}}/see-other\n\nbody\n", &Cancel::default());
    let r = response(&x);
    assert!(String::from_utf8_lossy(&r.body).contains(r#""method":"GET""#));

    // Another origin (localhost is not 127.0.0.1): shown, not followed,
    // and the credential never reaches it.
    let before = f.seen.lock().unwrap().len();
    let x = run(
        &f,
        "GET {{base}}/away\nAuthorization: Bearer {{token}}\n",
        &Cancel::default(),
    );
    let r = response(&x);
    assert_eq!(r.status, 302);
    assert!(
        r.not_followed
            .as_deref()
            .unwrap()
            .contains("leaves http://127.0.0.1")
    );
    let seen = f.seen.lock().unwrap();
    assert_eq!(seen.len(), before + 1, "only /away was requested: {seen:?}");
    drop(seen);

    let x = run(
        &f,
        "# @no-redirect\nGET {{base}}/redirect\n",
        &Cancel::default(),
    );
    let r = response(&x);
    assert_eq!(r.status, 302);
    assert!(r.not_followed.as_deref().unwrap().contains("@no-redirect"));

    let x = run(&f, "GET {{base}}/loop\n", &Cancel::default());
    let r = response(&x);
    assert_eq!(r.redirects.len(), MAX_REDIRECTS);
    assert!(r.not_followed.as_deref().unwrap().contains("more than"));
}

#[test]
fn a_stalled_body_is_cancelled_at_once_or_times_out() {
    let f = fixture();
    let cancel = Cancel::default();
    let c = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        c.cancel();
    });
    let started = Instant::now();
    let x = run(&f, "GET {{base}}/stall\n", &cancel);
    assert_eq!(x.outcome, Outcome::Cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );

    let started = Instant::now();
    let x = run(&f, "# @timeout 1\nGET {{base}}/stall\n", &Cancel::default());
    match &x.outcome {
        Outcome::Failed(why) => assert!(why.contains("stalled"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(started.elapsed() < Duration::from_secs(8));

    // Cancelled before it starts: nothing is sent.
    let before = f.seen.lock().unwrap().len();
    let cancel = Cancel::default();
    cancel.cancel();
    assert_eq!(
        run(&f, "GET {{base}}/get\n", &cancel).outcome,
        Outcome::Cancelled
    );
    assert_eq!(f.seen.lock().unwrap().len(), before);

    // A connection left to end by itself (Windows) is counted until it
    // does; the stalled server closes after 20 s.
    let until = Instant::now() + Duration::from_secs(40);
    while send::lingering() > 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(send::lingering(), 0);
}

#[test]
fn the_policy_refuses_plain_http_to_other_hosts_and_unreachable_ports_fail() {
    let f = fixture();
    let x = run(&f, "GET http://example.invalid/\n", &Cancel::default());
    match &x.outcome {
        Outcome::Failed(why) => assert!(why.contains("loopback"), "{why}"),
        other => panic!("{other:?}"),
    }
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    let x = run(
        &f,
        &format!("GET http://127.0.0.1:{port}/?t={{{{token}}}}\n"),
        &Cancel::default(),
    );
    match &x.outcome {
        Outcome::Failed(why) => assert!(!why.contains(SECRET), "{why}"),
        other => panic!("{other:?}"),
    }
}
