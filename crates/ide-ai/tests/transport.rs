//! The OpenAI-compatible adapter against local HTTP servers: cancellation
//! stops the connection, redirects are refused and secrets never leak.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ide_ai::{
    AiAction, AiContext, AiError, AiEvent, AiJob, AiProvider, AiRequest, Endpoint,
    OpenAiCompatibleProvider, Secret, Timeouts,
};

static SERIAL: Mutex<()> = Mutex::new(());

fn read_request(stream: &mut TcpStream) -> String {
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
                return String::from_utf8_lossy(&data).into_owned();
            }
        }
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return String::from_utf8_lossy(&data).into_owned(),
            Ok(n) => data.extend_from_slice(&buf[..n]),
        }
    }
}

/// Accept one request, write `head`, then hold the connection until the
/// client closes it. Tells when the request had arrived, then when the
/// close was seen.
fn stalling_server(head: &'static [u8]) -> (String, mpsc::Receiver<Instant>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        read_request(&mut stream);
        let _ = tx.send(Instant::now());
        let _ = stream.write_all(head);
        let mut buf = [0u8; 64];
        // Blocks until the client shuts the connection down.
        while matches!(stream.read(&mut buf), Ok(n) if n > 0) {}
        let _ = tx.send(Instant::now());
    });
    (url, rx)
}

fn request() -> AiRequest {
    AiRequest::new(
        AiAction::ExplainSelection,
        AiContext::for_selection(Some("a.rs"), "rust", "fn a() {}").unwrap(),
    )
}

fn provider(url: &str, secret: Option<&str>) -> OpenAiCompatibleProvider {
    OpenAiCompatibleProvider::new(
        Endpoint::parse(url).unwrap(),
        "m",
        secret.map(|s| Secret::new(s.to_owned())),
    )
    .unwrap()
}

#[test]
fn cancel_closes_a_stalled_stream_at_once() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let (url, closed) = stalling_server(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n",
    );
    let job = AiJob::spawn(Arc::new(provider(&url, None)), &request(), || {});
    assert_eq!(
        job.next_timeout(Duration::from_secs(5)),
        Some(AiEvent::Chunk("hi".into()))
    );
    // The server now sends nothing: the client is blocked in a read whose
    // timeout is 60 s.
    std::thread::sleep(Duration::from_millis(100));
    closed.recv().expect("the request arrived");
    let start = Instant::now();
    job.cancel();
    assert_eq!(
        job.next_timeout(Duration::from_secs(5)),
        Some(AiEvent::Cancelled)
    );
    let seen = closed
        .recv_timeout(Duration::from_secs(5))
        .expect("connection closed");
    assert!(
        seen.duration_since(start) < Duration::from_secs(2),
        "closed promptly, not after a timeout"
    );
}

#[test]
fn cancel_stops_a_server_that_never_answers() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let (url, closed) = stalling_server(b"");
    let job = AiJob::spawn(Arc::new(provider(&url, None)), &request(), || {});
    // Cancelled before it connected, it would never reach the server, and
    // there would be no connection to close (seen on a loaded runner).
    closed
        .recv_timeout(Duration::from_secs(30))
        .expect("the request arrived");
    let start = Instant::now();
    job.cancel();
    assert_eq!(
        job.next_timeout(Duration::from_secs(5)),
        Some(AiEvent::Cancelled)
    );
    let seen = closed
        .recv_timeout(Duration::from_secs(5))
        .expect("connection closed");
    assert!(seen.duration_since(start) < Duration::from_secs(2));
}

#[test]
fn cancelled_before_it_connects_a_request_is_never_sent() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let (url, arrived) = stalling_server(b"");
    let token = ide_ai::CancelToken::new();
    token.cancel();
    let result = provider(&url, None).stream(&request().messages(), &token, &mut |_| {});
    assert!(
        matches!(result, Err(ide_ai::AiError::Cancelled)),
        "{result:?}"
    );
    assert!(arrived.recv_timeout(Duration::from_millis(300)).is_err());
}

#[test]
fn a_silent_server_hits_the_bounded_response_timeout() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let (url, _closed) = stalling_server(b"");
    let provider = provider(&url, None).with_timeouts(Timeouts {
        connect: Duration::from_secs(2),
        response: Duration::from_millis(200),
        per_read: Duration::from_millis(200),
    });
    let start = Instant::now();
    let err = provider
        .stream(
            &request().messages(),
            &ide_ai::CancelToken::new(),
            &mut |_| {},
        )
        .unwrap_err();
    // A timeout is classified as such (and is retryable before output).
    assert!(matches!(err, AiError::Timeout(_)), "{err:?}");
    assert!(err.is_retryable());
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[test]
fn redirects_are_refused_so_the_key_never_moves() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap();
    elsewhere.set_nonblocking(true).unwrap();
    let target = format!("http://{}/steal", elsewhere.local_addr().unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(String::new()));
    let seen2 = Arc::clone(&seen);
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        *seen2.lock().unwrap() = read_request(&mut stream);
        let response = format!(
            "HTTP/1.1 307 Temporary Redirect\r\nLocation: {target}\r\nContent-Length: 0\r\n\r\n"
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.shutdown(std::net::Shutdown::Write);
        let mut rest = [0u8; 64];
        while matches!(stream.read(&mut rest), Ok(n) if n > 0) {}
    });
    let err = provider(&url, Some("sk-test-1234567890"))
        .stream(
            &request().messages(),
            &ide_ai::CancelToken::new(),
            &mut |_| {},
        )
        .unwrap_err();
    assert!(
        matches!(&err, AiError::Http { status: 307, message } if message.contains("redirect")),
        "{err:?}"
    );
    assert!(
        seen.lock().unwrap().contains("bearer sk-test-1234567890")
            || seen.lock().unwrap().contains("Bearer sk-test-1234567890")
    );
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        elsewhere.accept().is_err(),
        "the redirect target was never contacted"
    );
}

#[test]
fn secrets_are_scrubbed_from_errors_and_never_printed() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        read_request(&mut stream);
        let body = r#"{"error":{"message":"Incorrect API key provided: sk-test-1234567890"}}"#;
        let response = format!(
            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.shutdown(std::net::Shutdown::Write);
        let mut rest = [0u8; 64];
        while matches!(stream.read(&mut rest), Ok(n) if n > 0) {}
    });
    let provider = provider(&url, Some("sk-test-1234567890"));
    assert!(!format!("{provider:?}").contains("sk-test"));
    let err = provider
        .stream(
            &request().messages(),
            &ide_ai::CancelToken::new(),
            &mut |_| {},
        )
        .unwrap_err();
    let text = format!("{err} {err:?}");
    // 401 is reported as a credentials failure, with the key scrubbed.
    assert!(
        matches!(err, AiError::Auth(_)) && text.contains("<redacted>"),
        "{text}"
    );
    assert!(!text.contains("sk-test-1234567890"), "{text}");
}
