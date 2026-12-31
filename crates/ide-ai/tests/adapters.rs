//! The OpenAI, Anthropic and local adapters against controlled local HTTP
//! fixtures: request headers and bodies, typed stream events, fragmented
//! tool calls, usage, error classification, retry, cancellation, timeouts
//! and redirects. No paid API is contacted.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ide_ai::catalog::list_models;
use ide_ai::registry::{AiProviderId, ModelConfig, ModelId, ProviderConfig, ProviderKind};
use ide_ai::{
    AiError, AiEvent, AiJob, AiLimits, AiProvider, AnthropicProvider, CancelToken, ChatMessage,
    Count, Endpoint, ModelCapabilities, ModelRequest, OpenAiCompatibleProvider, Secret,
    SecretSource, StopReason, StreamEvent, Timeouts, ToolSpec, Usage, wire,
};
use serde_json::{Value, json};

static SERIAL: Mutex<()> = Mutex::new(());

/// The request as received: lowercase header block and body.
struct Received {
    head: String,
    body: String,
}

fn read_request(stream: &mut TcpStream) -> Received {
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
                return Received {
                    body: String::from_utf8_lossy(&data[end + 4..end + 4 + length]).into_owned(),
                    head,
                };
            }
        }
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => {
                return Received {
                    head: String::from_utf8_lossy(&data).to_ascii_lowercase(),
                    body: String::new(),
                };
            }
            Ok(n) => data.extend_from_slice(&buf[..n]),
        }
    }
}

/// Serve one scripted response per connection, in order. Each received
/// request is reported on the channel.
fn serve(responses: Vec<String>) -> (String, mpsc::Receiver<Received>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for response in responses {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let request = read_request(&mut stream);
            let _ = tx.send(request);
            let _ = stream.write_all(response.as_bytes());
            // Close gracefully (Windows resets sockets with unread input).
            let _ = stream.shutdown(std::net::Shutdown::Write);
            let mut rest = [0u8; 1024];
            while matches!(stream.read(&mut rest), Ok(n) if n > 0) {}
        }
    });
    (url, rx)
}

fn sse(events: &[String]) -> String {
    let mut text = String::from(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
    );
    for event in events {
        text.push_str(event);
        text.push_str("\n\n");
    }
    text
}

fn json_response(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

fn anthropic_event(value: Value) -> String {
    format!("event: {}\ndata: {value}", value["type"].as_str().unwrap())
}

fn openai_chunk(value: Value) -> String {
    format!("data: {value}")
}

fn tools() -> Vec<ToolSpec> {
    vec![ToolSpec {
        name: "read_file".into(),
        description: "Read a workspace file".into(),
        input_schema: json!({"type": "object", "properties": {"path": {"type": "string"}}}),
    }]
}

fn request(with_tools: bool) -> ModelRequest {
    ModelRequest {
        system: Some("You are terse.".into()),
        messages: vec![ChatMessage {
            role: "user",
            content: "What does main do?".into(),
        }],
        tools: if with_tools { tools() } else { Vec::new() },
        max_output_tokens: Some(512),
        exchanges: Vec::new(),
    }
}

fn tool_caps() -> ModelCapabilities {
    ModelCapabilities {
        tools: true,
        usage: true,
        output_tokens: Some(512),
        ..ModelCapabilities::default()
    }
}

fn collect(
    provider: &dyn AiProvider,
    request: &ModelRequest,
) -> (Vec<StreamEvent>, Result<(), AiError>) {
    let mut events = Vec::new();
    let result = provider.stream_events(request, &CancelToken::new(), &mut |e| events.push(e));
    (events, result)
}

fn anthropic(url: &str) -> AnthropicProvider {
    AnthropicProvider::new(
        Endpoint::parse(url).unwrap(),
        "test-model",
        Some(Secret::new("sk-ant-test-secret-0000".into())),
        None,
        tool_caps(),
    )
    .unwrap()
}

fn openai(url: &str, kind: ProviderKind, caps: ModelCapabilities) -> OpenAiCompatibleProvider {
    let secret = (kind != ProviderKind::Local).then(|| Secret::new("sk-test-openai-0000".into()));
    OpenAiCompatibleProvider::new(Endpoint::parse(url).unwrap(), "test-model", secret)
        .unwrap()
        .with_kind(kind, caps)
        .unwrap()
}

fn anthropic_success() -> Vec<String> {
    vec![
        anthropic_event(
            json!({"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","content":[],"model":"test-model","stop_reason":null,"usage":{"input_tokens":5,"cache_creation_input_tokens":3,"cache_read_input_tokens":17,"output_tokens":1}}}),
        ),
        anthropic_event(json!({"type":"ping"})),
        anthropic_event(
            json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}),
        ),
        anthropic_event(
            json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hidden"}}),
        ),
        anthropic_event(json!({"type":"content_block_stop","index":0})),
        anthropic_event(
            json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}),
        ),
        anthropic_event(
            json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"It "}}),
        ),
        anthropic_event(
            json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"reads."}}),
        ),
        anthropic_event(json!({"type":"content_block_stop","index":1})),
        anthropic_event(
            json!({"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_1","name":"read_file","input":{}}}),
        ),
        anthropic_event(
            json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":""}}),
        ),
        anthropic_event(
            json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"path\": \"src/"}}),
        ),
        anthropic_event(
            json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"main.rs\"}"}}),
        ),
        anthropic_event(json!({"type":"content_block_stop","index":2})),
        anthropic_event(json!({"type":"some_future_event","detail":1})),
        anthropic_event(
            json!({"type":"message_delta","delta":{"stop_reason":"tool_use","stop_sequence":null},"usage":{"output_tokens":42}}),
        ),
        anthropic_event(json!({"type":"message_stop"})),
    ]
}

#[test]
fn anthropic_sends_its_headers_and_the_previewed_body_and_normalizes_events() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let (url, requests) = serve(vec![sse(&anthropic_success())]);
    let provider = anthropic(&url);
    let request = request(true);
    let (events, result) = collect(&provider, &request);
    result.unwrap();
    let received = requests.recv().unwrap();
    assert!(
        received.head.starts_with("post /v1/messages "),
        "{}",
        received.head
    );
    assert!(received.head.contains("x-api-key: sk-ant-test-secret-0000"));
    assert!(received.head.contains("anthropic-version: 2026-10-21"));
    assert!(
        !received.head.contains("authorization:"),
        "one credential header only"
    );
    // The body is exactly what the preview shows.
    let previewed = wire::body(
        ProviderKind::Anthropic,
        "test-model",
        &tool_caps(),
        &request,
    )
    .unwrap();
    assert_eq!(received.body, previewed);
    let body: Value = serde_json::from_str(&received.body).unwrap();
    assert_eq!(body["system"], "You are terse.");
    assert_eq!(body["max_tokens"], 512);
    assert_eq!(body["stream"], true);
    assert_eq!(body["tools"][0]["name"], "read_file");
    assert!(body.get("temperature").is_none());

    assert_eq!(
        events,
        vec![
            StreamEvent::Text("It ".into()),
            StreamEvent::Text("reads.".into()),
            StreamEvent::ToolCall(ide_ai::ToolCall {
                id: "toolu_1".into(),
                name: "read_file".into(),
                arguments: json!({"path": "src/main.rs"}),
            }),
            StreamEvent::Usage(Usage {
                input: Count::Actual(25),
                output: Count::Actual(42),
                cached: Count::Actual(17),
            }),
            StreamEvent::Stop(StopReason::ToolUse),
        ]
    );
}

#[test]
fn anthropic_errors_are_classified() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let error = |status: &str, kind: &str, message: &str| {
        json_response(
            status,
            &json!({"type":"error","error":{"type":kind,"message":message}}).to_string(),
        )
    };
    let (url, _requests) = serve(vec![
        error(
            "401 Unauthorized",
            "authentication_error",
            "invalid x-api-key",
        ),
        error("429 Too Many Requests", "rate_limit_error", "slow down"),
        error("404 Not Found", "not_found_error", "model: test-model"),
        error("529 Overloaded", "overloaded_error", "Overloaded"),
        error("400 Bad Request", "invalid_request_error", "bad field"),
    ]);
    let provider = anthropic(&url);
    let mut errors = Vec::new();
    for _ in 0..5 {
        errors.push(collect(&provider, &request(false)).1.unwrap_err());
    }
    assert!(
        matches!(&errors[0], AiError::Auth(m) if m.contains("x-api-key")),
        "{errors:?}"
    );
    assert!(matches!(&errors[1], AiError::RateLimited(_)), "{errors:?}");
    assert!(matches!(&errors[2], AiError::ModelUnavailable(m) if m.contains("test-model")));
    assert!(matches!(&errors[3], AiError::Unavailable(_)), "{errors:?}");
    assert!(
        matches!(&errors[4], AiError::Http { status: 400, .. }),
        "{errors:?}"
    );
    assert!(!errors[0].is_retryable() && errors[1].is_retryable() && errors[3].is_retryable());
    assert!(
        !errors[2].is_retryable(),
        "a missing model is not retried or replaced"
    );
}

#[test]
fn anthropic_stream_errors_and_truncation_fail_the_request() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let start = anthropic_event(
        json!({"type":"message_start","message":{"usage":{"input_tokens":3,"output_tokens":1}}}),
    );
    let (url, _requests) = serve(vec![
        sse(&[
            start.clone(),
            anthropic_event(
                json!({"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}),
            ),
        ]),
        // Ends without message_stop.
        sse(&[
            start.clone(),
            anthropic_event(
                json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
            ),
        ]),
        // A tool call whose JSON never completes.
        sse(&[
            start.clone(),
            anthropic_event(
                json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t","name":"read_file","input":{}}}),
            ),
            anthropic_event(
                json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"path\":"}}),
            ),
            anthropic_event(json!({"type":"content_block_stop","index":0})),
        ]),
        // A delta before message_start.
        sse(&[anthropic_event(
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"x"}}),
        )]),
    ]);
    let provider = anthropic(&url);
    let overloaded = collect(&provider, &request(false)).1.unwrap_err();
    assert!(
        matches!(overloaded, AiError::Unavailable(_)),
        "{overloaded:?}"
    );
    let truncated = collect(&provider, &request(false)).1.unwrap_err();
    assert!(
        matches!(&truncated, AiError::Protocol(m) if m.contains("message_stop")),
        "{truncated:?}"
    );
    let (events, result) = collect(&provider, &request(true));
    assert!(matches!(result, Err(AiError::Protocol(m)) if m.contains("invalid JSON")));
    assert!(
        events
            .iter()
            .all(|e| !matches!(e, StreamEvent::ToolCall(_))),
        "no partial call"
    );
    let early = collect(&provider, &request(false)).1.unwrap_err();
    assert!(matches!(&early, AiError::Protocol(m) if m.contains("before message_start")));
}

#[test]
fn openai_official_assembles_fragmented_tool_calls_and_reports_usage() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let (url, requests) = serve(vec![sse(&[
        openai_chunk(
            json!({"choices":[{"index":0,"delta":{"role":"assistant","content":""},"finish_reason":null}]}),
        ),
        openai_chunk(
            json!({"choices":[{"index":0,"delta":{"content":"Checking."},"finish_reason":null}]}),
        ),
        openai_chunk(
            json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"read_file","arguments":""}}]},"finish_reason":null}]}),
        ),
        openai_chunk(
            json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":1,"id":"call_2","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"b.rs\"}"}}]},"finish_reason":null}]}),
        ),
        openai_chunk(
            json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"path\":"}}]},"finish_reason":null}]}),
        ),
        openai_chunk(
            json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"a.rs\"}"}}]},"finish_reason":null}]}),
        ),
        openai_chunk(json!({"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]})),
        openai_chunk(
            json!({"choices":[],"usage":{"prompt_tokens":30,"completion_tokens":12,"total_tokens":42,"prompt_tokens_details":{"cached_tokens":20}}}),
        ),
        "data: [DONE]".into(),
    ])]);
    let caps = tool_caps();
    let provider = openai(&url, ProviderKind::OpenAi, caps);
    let request = request(true);
    let (events, result) = collect(&provider, &request);
    result.unwrap();
    let received = requests.recv().unwrap();
    assert!(received.head.starts_with("post /v1/chat/completions "));
    assert!(
        received
            .head
            .contains("authorization: bearer sk-test-openai-0000")
    );
    assert_eq!(
        received.body,
        wire::body(ProviderKind::OpenAi, "test-model", &caps, &request).unwrap()
    );
    let body: Value = serde_json::from_str(&received.body).unwrap();
    assert_eq!(body["stream_options"]["include_usage"], true);
    assert_eq!(body["max_completion_tokens"], 512);
    assert_eq!(body["tools"][0]["function"]["name"], "read_file");

    assert_eq!(
        events,
        vec![
            StreamEvent::Text("Checking.".into()),
            StreamEvent::ToolCall(ide_ai::ToolCall {
                id: "call_1".into(),
                name: "read_file".into(),
                arguments: json!({"path": "a.rs"}),
            }),
            StreamEvent::ToolCall(ide_ai::ToolCall {
                id: "call_2".into(),
                name: "read_file".into(),
                arguments: json!({"path": "b.rs"}),
            }),
            StreamEvent::Usage(Usage {
                input: Count::Actual(30),
                output: Count::Actual(12),
                cached: Count::Actual(20),
            }),
            StreamEvent::Stop(StopReason::ToolUse),
        ]
    );
}

#[test]
fn local_servers_need_loopback_no_key_and_report_unknown_usage() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let refused = OpenAiCompatibleProvider::new(
        Endpoint::parse("https://models.example.com/v1").unwrap(),
        "m",
        None,
    )
    .unwrap()
    .with_kind(ProviderKind::Local, ModelCapabilities::default());
    assert!(matches!(refused, Err(AiError::NotConfigured(m)) if m.contains("loopback")));

    let (url, requests) = serve(vec![sse(&[
        openai_chunk(json!({"choices":[{"delta":{"content":"Hi"},"finish_reason":null}]})),
        openai_chunk(json!({"choices":[{"delta":{},"finish_reason":"stop"}]})),
        "data: [DONE]".into(),
    ])]);
    let provider = openai(&url, ProviderKind::Local, ModelCapabilities::default());
    let (events, result) = collect(&provider, &request(false));
    result.unwrap();
    let received = requests.recv().unwrap();
    assert!(!received.head.contains("authorization:"));
    let body: Value = serde_json::from_str(&received.body).unwrap();
    assert_eq!(body["max_tokens"], 512, "local servers take max_tokens");
    assert!(body.get("stream_options").is_none());
    assert_eq!(
        events,
        vec![
            StreamEvent::Text("Hi".into()),
            StreamEvent::Usage(Usage::default()),
            StreamEvent::Stop(StopReason::EndTurn),
        ],
        "usage the server did not report stays unknown"
    );
    assert_eq!(Usage::default().input, Count::Unknown);
}

#[test]
fn compatible_servers_with_bad_tool_calls_fail_instead_of_guessing() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let (url, _requests) = serve(vec![
        sse(&[
            openai_chunk(
                json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c","function":{"name":"delete_everything","arguments":"{}"}}]},"finish_reason":null}]}),
            ),
            openai_chunk(json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}]})),
            "data: [DONE]".into(),
        ]),
        sse(&[openai_chunk(
            json!({"choices":[{"delta":{"tool_calls":[{"id":"c","function":{"name":"read_file","arguments":"{}"}}]},"finish_reason":null}]}),
        )]),
        sse(&[openai_chunk(
            json!({"error":{"message":"model overloaded","type":"server_error"}}),
        )]),
    ]);
    let provider = openai(&url, ProviderKind::OpenAiCompatible, tool_caps());
    let undeclared = collect(&provider, &request(true)).1.unwrap_err();
    assert!(
        matches!(&undeclared, AiError::Protocol(m) if m.contains("did not offer")),
        "{undeclared:?}"
    );
    let no_index = collect(&provider, &request(true)).1.unwrap_err();
    assert!(
        matches!(&no_index, AiError::Protocol(m) if m.contains("no index")),
        "{no_index:?}"
    );
    let mid = collect(&provider, &request(false)).1.unwrap_err();
    assert!(
        matches!(&mid, AiError::Protocol(m) if m.contains("overloaded")),
        "{mid:?}"
    );
}

#[test]
fn failures_before_output_are_retried_once_and_jobs_carry_usage() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let (url, requests) = serve(vec![
        json_response(
            "529 Overloaded",
            &json!({"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}})
                .to_string(),
        ),
        sse(&anthropic_success()),
    ]);
    let limits = AiLimits {
        max_retries: 1,
        retry_backoff: Duration::from_millis(10),
        ..AiLimits::default()
    };
    let job = AiJob::spawn_model(Arc::new(anthropic(&url)), request(true), limits, || {});
    let mut events = Vec::new();
    while let Some(event) = job.next_timeout(Duration::from_secs(5)) {
        let terminal = event.is_terminal();
        events.push(event);
        if terminal {
            break;
        }
    }
    assert_eq!(requests.iter().take(2).count(), 2, "one retry");
    assert_eq!(events.last(), Some(&AiEvent::Finished), "{events:?}");
    assert!(events.contains(&AiEvent::Usage(Usage {
        input: Count::Actual(25),
        output: Count::Actual(42),
        cached: Count::Actual(17),
    })));
    assert!(events.contains(&AiEvent::Stopped(StopReason::ToolUse)));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AiEvent::ToolCall(c) if c.name == "read_file"))
    );

    // A failure after output is never retried.
    let (url, requests) = serve(vec![sse(&[
        anthropic_event(
            json!({"type":"message_start","message":{"usage":{"input_tokens":3,"output_tokens":1}}}),
        ),
        anthropic_event(
            json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        ),
        anthropic_event(
            json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"partial"}}),
        ),
        anthropic_event(
            json!({"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}),
        ),
    ])]);
    let job = AiJob::spawn_model(Arc::new(anthropic(&url)), request(false), limits, || {});
    let mut last = None;
    while let Some(event) = job.next_timeout(Duration::from_secs(5)) {
        let terminal = event.is_terminal();
        last = Some(event);
        if terminal {
            break;
        }
    }
    assert!(matches!(last, Some(AiEvent::Failed(m)) if m.contains("overloaded")));
    assert_eq!(requests.iter().count(), 1, "no second request after output");
}

#[test]
fn anthropic_cancel_timeout_and_redirects() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    // A stalled stream: cancel closes the connection at once.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (closed_tx, closed) = mpsc::channel();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        read_request(&mut stream);
        let _ = stream.write_all(
            sse(&[anthropic_event(
                json!({"type":"message_start","message":{"usage":{"input_tokens":1}}}),
            )])
            .as_bytes(),
        );
        let mut buf = [0u8; 64];
        while matches!(stream.read(&mut buf), Ok(n) if n > 0) {}
        let _ = closed_tx.send(Instant::now());
    });
    let job = AiJob::spawn_model(
        Arc::new(anthropic(&url)),
        request(false),
        AiLimits::default(),
        || {},
    );
    thread::sleep(Duration::from_millis(100));
    let cancelled_at = Instant::now();
    job.cancel();
    assert_eq!(
        job.next_timeout(Duration::from_secs(5)),
        Some(AiEvent::Cancelled)
    );
    let closed_at = closed
        .recv_timeout(Duration::from_secs(5))
        .expect("connection closed");
    assert!(closed_at.duration_since(cancelled_at) < Duration::from_secs(2));

    // A silent server hits the bounded response timeout.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        read_request(&mut stream);
        thread::sleep(Duration::from_secs(3));
    });
    let provider = anthropic(&url).with_timeouts(Timeouts {
        connect: Duration::from_secs(1),
        response: Duration::from_millis(300),
        per_read: Duration::from_millis(300),
    });
    let err = collect(&provider, &request(false)).1.unwrap_err();
    assert!(matches!(err, AiError::Timeout(_)), "{err:?}");

    // Redirects are refused, so the key never moves to another origin.
    let (url, _requests) = serve(vec![
        "HTTP/1.1 307 Temporary Redirect\r\nLocation: https://elsewhere.example/v1/messages\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
    ]);
    let err = collect(&anthropic(&url), &request(false)).1.unwrap_err();
    assert!(matches!(&err, AiError::Http { status: 307, message } if message.contains("redirect")));
}

#[test]
fn model_catalogs_are_fetched_only_on_request_with_provider_headers() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let (url, requests) = serve(vec![
        json_response(
            "200 OK",
            &json!({"data":[{"type":"model","id":"model-a","display_name":"Model A","max_input_tokens":200000,"max_tokens":64000}],"has_more":true,"first_id":"model-a","last_id":"model-a"}).to_string(),
        ),
        json_response(
            "200 OK",
            &json!({"data":[{"type":"model","id":"model-b","display_name":"Model B"}],"has_more":false,"first_id":"model-b","last_id":"model-b"}).to_string(),
        ),
        json_response(
            "200 OK",
            &json!({"object":"list","data":[{"id":"llama-local","object":"model"}]}).to_string(),
        ),
    ]);
    let config = |kind: ProviderKind, api_version: Option<&str>| ProviderConfig {
        id: AiProviderId::new("p").unwrap(),
        kind: kind.into(),
        endpoint: Endpoint::parse(&url).unwrap(),
        secret: Some(SecretSource::Env("UNUSED".into())),
        api_version: api_version.map(str::to_owned),
        models: vec![ModelConfig::new(ModelId::new("configured").unwrap())],
    };
    let secret = Secret::new("sk-ant-catalog-0000".into());
    let catalog = list_models(
        ProviderKind::Anthropic,
        &config(ProviderKind::Anthropic, Some("2023-06-01")),
        Some(&secret),
        Timeouts::default(),
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(
        catalog
            .models
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        ["model-a", "model-b"]
    );
    assert_eq!(catalog.models[0].context_tokens, Some(200_000));
    assert_eq!(catalog.models[0].output_tokens, Some(64_000));
    let first = requests.recv().unwrap();
    assert!(
        first.head.starts_with("get /v1/models?limit=100 "),
        "{}",
        first.head
    );
    assert!(first.head.contains("x-api-key: sk-ant-catalog-0000"));
    assert!(
        first.head.contains("anthropic-version: 2023-06-01"),
        "configured version is used"
    );
    let second = requests.recv().unwrap();
    assert!(
        second
            .head
            .starts_with("get /v1/models?limit=100&after_id=model-a ")
    );

    let local = list_models(
        ProviderKind::Local,
        &config(ProviderKind::Local, None),
        None,
        Timeouts::default(),
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(local.models[0].id, "llama-local");
    let third = requests.recv().unwrap();
    assert!(third.head.starts_with("get /v1/models "));
    assert!(!third.head.contains("authorization:"));
}
