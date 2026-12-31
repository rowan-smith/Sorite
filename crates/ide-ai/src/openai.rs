//! Adapter for servers implementing the OpenAI Chat Completions API
//! (`POST {base_url}/chat/completions` with `stream: true`, Server-Sent
//! Events whose `data:` lines carry `choices[0].delta.content`, terminated
//! by `data: [DONE]`). Hosted services and local servers such as Ollama or
//! LM Studio expose this shape.
//!
//! Beyond text, the stream carries tool-call fragments
//! (`choices[0].delta.tool_calls[]`, keyed by `index`), a `finish_reason`
//! and, when `stream_options.include_usage` was sent, a final chunk with
//! `usage` and empty `choices`. All are normalized into [`StreamEvent`]s.

use std::time::Duration;

use crate::endpoint::{Endpoint, Secret, SecretSource, process_env};
use crate::http;
use crate::model::{
    Count, ModelCapabilities, ModelRequest, StopReason, StreamEvent, ToolAssembler, Usage,
};
use crate::registry::ProviderKind;
use crate::wire;
use crate::{AiError, AiProvider, CancelToken, ChatMessage, ProviderDescription};

/// User configuration. The API key is never stored in configuration; only
/// the *name* of the environment variable holding it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenAiCompatibleConfig {
    /// e.g. `https://api.openai.com/v1` or `http://localhost:11434/v1`.
    pub base_url: String,
    pub model: String,
    /// Environment variable containing the API key; `None` for local servers
    /// that need no key.
    pub api_key_env: Option<String>,
}

/// Connection timeouts. Cancellation does not wait for them: it shuts the
/// connection down (see [`OpenAiCompatibleProvider::stream`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    pub connect: Duration,
    /// Until the response headers arrive.
    pub response: Duration,
    /// Longest silence between reads of a streaming body.
    pub per_read: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(10),
            response: Duration::from_secs(60),
            per_read: Duration::from_secs(60),
        }
    }
}

/// Which OpenAI-shaped server this is. The wire format is the same Chat
/// Completions stream; the differences are recorded in [`crate::wire`].
#[derive(Debug)]
pub struct OpenAiCompatibleProvider {
    endpoint: Endpoint,
    model: String,
    secret: Option<Secret>,
    timeouts: Timeouts,
    kind: ProviderKind,
    capabilities: ModelCapabilities,
}

impl OpenAiCompatibleProvider {
    /// Build a provider from validated parts. No network traffic happens
    /// here or until [`AiProvider::stream`].
    pub fn new(endpoint: Endpoint, model: &str, secret: Option<Secret>) -> Result<Self, AiError> {
        if model.trim().is_empty() {
            return Err(AiError::NotConfigured("model is empty".into()));
        }
        Ok(Self {
            endpoint,
            model: model.to_owned(),
            secret,
            timeouts: Timeouts::default(),
            kind: ProviderKind::OpenAiCompatible,
            capabilities: ModelCapabilities::default(),
        })
    }

    /// The official OpenAI API, an OpenAI-compatible server or a local
    /// (loopback) server, with the model's configured capabilities.
    pub fn with_kind(
        mut self,
        kind: ProviderKind,
        capabilities: ModelCapabilities,
    ) -> Result<Self, AiError> {
        match kind {
            ProviderKind::Anthropic => {
                return Err(AiError::NotConfigured(
                    "an Anthropic provider needs the Anthropic adapter".into(),
                ));
            }
            ProviderKind::Local if !self.endpoint.is_loopback() => {
                return Err(AiError::NotConfigured(
                    "a local provider must use a loopback address (localhost, 127.0.0.1 or ::1)"
                        .into(),
                ));
            }
            ProviderKind::OpenAi if self.secret.is_none() => {
                return Err(AiError::NotConfigured(
                    "the OpenAI API needs an API key (api_key_env)".into(),
                ));
            }
            _ => {}
        }
        self.kind = kind;
        self.capabilities = capabilities;
        Ok(self)
    }

    pub fn with_timeouts(mut self, timeouts: Timeouts) -> Self {
        self.timeouts = timeouts;
        self
    }

    /// Build from user configuration, reading the key from the process
    /// environment.
    pub fn from_config(config: OpenAiCompatibleConfig) -> Result<Self, AiError> {
        let endpoint = Endpoint::parse(&config.base_url)?;
        let secret = config
            .api_key_env
            .map(|name| SecretSource::Env(name).resolve(&process_env))
            .transpose()?;
        Self::new(endpoint, &config.model, secret)
    }

    fn url(&self) -> String {
        self.endpoint.join("chat/completions")
    }

    fn name(&self) -> &'static str {
        match self.kind {
            ProviderKind::OpenAi => "OpenAI",
            ProviderKind::Local => "Local server",
            _ => "OpenAI-compatible",
        }
    }
}

impl AiProvider for OpenAiCompatibleProvider {
    fn describe(&self) -> ProviderDescription {
        ProviderDescription {
            name: self.name().into(),
            endpoint: self.url(),
            model: self.model.clone(),
        }
    }

    fn stream(
        &self,
        messages: &[ChatMessage],
        cancel: &CancelToken,
        on_chunk: &mut dyn FnMut(&str),
    ) -> Result<(), AiError> {
        let request = ModelRequest::from_messages(messages.to_vec());
        self.stream_events(&request, cancel, &mut |event| {
            if let StreamEvent::Text(text) = event {
                on_chunk(&text);
            }
        })
    }

    fn request_body(&self, request: &ModelRequest) -> Result<String, AiError> {
        wire::body(self.kind, &self.model, &self.capabilities, request)
    }

    fn stream_events(
        &self,
        request: &ModelRequest,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(StreamEvent),
    ) -> Result<(), AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        let body = self.request_body(request)?;
        let secret = self.secret.as_ref();
        let mut outgoing = http::request(
            ide_process::outbound::Method::Post,
            &self.endpoint,
            &self.url(),
            self.timeouts,
        )
        .header("Accept", "text/event-stream")
        .header("Content-Type", "application/json");
        if let Some(secret) = secret {
            outgoing = outgoing.header("Authorization", format!("Bearer {}", secret.expose()));
        }
        let response = http::send(outgoing, Some(body.as_bytes()), cancel, secret)?;
        let status = response.status();
        let mut reader = response.into_reader();
        if !(200..300).contains(&status) {
            let text = http::read_error_body(&mut reader);
            return Err(http::status_error(status, &text, secret));
        }

        let mut sse = http::SseReader::new(reader);
        let mut tools = ToolAssembler::new(&request.tools);
        let mut usage: Option<Usage> = None;
        let mut stop: Option<StopReason> = None;
        loop {
            let Some(line) = sse.next_line(cancel, secret)? else {
                return Err(AiError::Protocol("stream ended without [DONE]".into()));
            };
            let http::SseLine::Data(data) = line else {
                continue; // comments, event names, blank separators
            };
            if data == "[DONE]" {
                for call in tools.finish_all()? {
                    on_event(StreamEvent::ToolCall(call));
                }
                on_event(StreamEvent::Usage(usage.unwrap_or_default()));
                if let Some(stop) = stop {
                    on_event(StreamEvent::Stop(stop));
                }
                return Ok(());
            }
            let value = http::parse_event(data)?;
            if let Some(message) = value["error"]["message"].as_str() {
                let kind = value["error"]["type"].as_str().unwrap_or_default();
                let message = http::scrub(secret, message.to_owned());
                return Err(match http::classify(0, kind, message) {
                    AiError::Http { message, .. } => AiError::Protocol(message),
                    other => other,
                });
            }
            if let Some(reported) = value.get("usage").filter(|u| u.is_object()) {
                let count =
                    |key: &str| reported[key].as_u64().map_or(Count::Unknown, Count::Actual);
                usage = Some(Usage {
                    input: count("prompt_tokens"),
                    output: count("completion_tokens"),
                    cached: reported["prompt_tokens_details"]["cached_tokens"]
                        .as_u64()
                        .map_or(Count::Unknown, Count::Actual),
                });
            }
            let choice = &value["choices"][0];
            let delta = &choice["delta"];
            if let Some(content) = delta["content"].as_str()
                && !content.is_empty()
            {
                on_event(StreamEvent::Text(content.to_owned()));
            }
            if let Some(refusal) = delta["refusal"].as_str()
                && !refusal.is_empty()
            {
                on_event(StreamEvent::Text(refusal.to_owned()));
                stop = Some(StopReason::Refusal);
            }
            if let Some(calls) = delta["tool_calls"].as_array() {
                for call in calls {
                    let index = call["index"].as_u64().ok_or_else(|| {
                        AiError::Protocol("a tool call fragment has no index".into())
                    })?;
                    tools.fragment(
                        index,
                        call["id"].as_str(),
                        call["function"]["name"].as_str(),
                        call["function"]["arguments"].as_str().unwrap_or_default(),
                    )?;
                }
            }
            if let Some(reason) = choice["finish_reason"].as_str() {
                for call in tools.finish_all()? {
                    on_event(StreamEvent::ToolCall(call));
                }
                if stop != Some(StopReason::Refusal) {
                    stop = Some(StopReason::from_openai(reason));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::MAX_STREAM_BYTES;
    use serde_json::Value;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    /// Minimal HTTP server answering one request with `response`, returning the
    /// raw request it received.
    fn serve_once(response: &'static str) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = stream.read(&mut buf).unwrap();
                request.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&request);
                if let Some(head_end) = text.find("\r\n\r\n") {
                    let length = text[..head_end]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    let chunked = text[..head_end]
                        .to_ascii_lowercase()
                        .contains("transfer-encoding: chunked");
                    if (chunked && text.ends_with("0\r\n\r\n"))
                        || (!chunked && request.len() >= head_end + 4 + length)
                    {
                        break;
                    }
                }
            }
            stream.write_all(response.as_bytes()).unwrap();
            String::from_utf8_lossy(&request).into_owned()
        });
        (url, handle)
    }

    fn messages() -> Vec<ChatMessage> {
        vec![ChatMessage {
            role: "user",
            content: "hi".into(),
        }]
    }

    #[test]
    fn streams_server_sent_events() {
        let (url, server) = serve_once(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n\
             : keep-alive\n\n\
             data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n\
             data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n\
             data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\n\
             data: [DONE]\n\n",
        );
        let provider = OpenAiCompatibleProvider::from_config(OpenAiCompatibleConfig {
            base_url: url,
            model: "test-model".into(),
            api_key_env: None,
        })
        .unwrap();
        let mut text = String::new();
        provider
            .stream(&messages(), &CancelToken::new(), &mut |c| text.push_str(c))
            .unwrap();
        assert_eq!(text, "Hello");
        let request = server.join().unwrap();
        assert!(request.starts_with("POST /v1/chat/completions"));
        let body: Value = serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["stream"], true);
        assert_eq!(body["model"], "test-model");
        assert_eq!(body["messages"][0]["content"], "hi");
        assert!(!request.to_ascii_lowercase().contains("authorization"));
    }

    fn provider(url: String) -> OpenAiCompatibleProvider {
        OpenAiCompatibleProvider::from_config(OpenAiCompatibleConfig {
            base_url: url,
            model: "m".into(),
            api_key_env: None,
        })
        .unwrap()
    }

    /// Serves a header, then `body` produced lazily (so huge streams are not
    /// built in memory up front); ignores write errors once the client hangs up.
    fn serve_stream(body: impl FnOnce(&mut dyn Write) + Send + 'static) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            read_request(&mut stream);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            );
            body(&mut stream);
            // Close gracefully: closing a socket with unread input makes
            // Windows reset the connection, and the client can lose the
            // response before reading it (os error 10053).
            let _ = stream.shutdown(std::net::Shutdown::Write);
            let mut rest = [0u8; 1024];
            while matches!(stream.read(&mut rest), Ok(n) if n > 0) {}
        });
        url
    }

    /// Read the whole request: headers, then `Content-Length` body bytes.
    fn read_request(stream: &mut std::net::TcpStream) {
        let mut data = Vec::new();
        let mut buf = [0u8; 4096];
        let header_end = loop {
            if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => data.extend_from_slice(&buf[..n]),
            }
        };
        let headers = String::from_utf8_lossy(&data[..header_end]).to_ascii_lowercase();
        let length: usize = headers
            .lines()
            .find_map(|l| l.strip_prefix("content-length:"))
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        while data.len() < header_end + length {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => data.extend_from_slice(&buf[..n]),
            }
        }
    }

    #[test]
    fn rejects_an_event_line_without_end() {
        let url = serve_stream(|out| {
            let chunk = vec![b'x'; 8192];
            for _ in 0..64 {
                if out.write_all(&chunk).is_err() {
                    return;
                }
            }
        });
        let err = provider(url)
            .stream(&messages(), &CancelToken::new(), &mut |_| {})
            .unwrap_err();
        assert!(
            matches!(&err, AiError::Protocol(m) if m.contains("event line too long")),
            "{err:?}"
        );
    }

    #[test]
    fn stops_an_endless_stream_at_the_byte_limit() {
        let url = serve_stream(|out| {
            let event = b"data: {\"choices\":[{\"delta\":{\"content\":\"spam\"}}]}\n\n";
            loop {
                if out.write_all(event).is_err() {
                    return;
                }
            }
        });
        let mut received = 0usize;
        let err = provider(url)
            .stream(&messages(), &CancelToken::new(), &mut |c| {
                received += c.len()
            })
            .unwrap_err();
        assert!(
            matches!(&err, AiError::Protocol(m) if m.contains("exceeded")),
            "{err:?}"
        );
        assert!(received > 0 && received < MAX_STREAM_BYTES);
    }

    #[test]
    fn rejects_malformed_events_and_cancels_mid_stream() {
        let url = serve_stream(|out| {
            let _ = out.write_all(b"data: {not json\n\n");
        });
        let err = provider(url)
            .stream(&messages(), &CancelToken::new(), &mut |_| {})
            .unwrap_err();
        assert!(
            matches!(&err, AiError::Protocol(m) if m.contains("invalid event")),
            "{err:?}"
        );

        let url = serve_stream(|out| {
            let event = b"data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\n";
            for _ in 0..10_000 {
                if out.write_all(event).is_err() {
                    return;
                }
            }
        });
        let cancel = CancelToken::new();
        let mut seen = 0;
        let err = provider(url)
            .stream(&messages(), &cancel.clone(), &mut |_| {
                seen += 1;
                if seen == 3 {
                    cancel.cancel();
                }
            })
            .unwrap_err();
        assert_eq!(err, AiError::Cancelled);
        assert_eq!(seen, 3);
    }

    #[test]
    fn reports_http_errors_with_provider_message() {
        let (url, _server) = serve_once(
            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: 39\r\n\r\n\
             {\"error\":{\"message\":\"bad key given\"}}\n",
        );
        let provider = OpenAiCompatibleProvider::from_config(OpenAiCompatibleConfig {
            base_url: url,
            model: "m".into(),
            api_key_env: None,
        })
        .unwrap();
        let err = provider
            .stream(&messages(), &CancelToken::new(), &mut |_| {})
            .unwrap_err();
        assert_eq!(err, AiError::Auth("bad key given".into()));
    }

    #[test]
    fn configuration_is_validated_without_network() {
        let missing = OpenAiCompatibleProvider::from_config(OpenAiCompatibleConfig {
            base_url: "https://example.invalid/v1".into(),
            model: "m".into(),
            api_key_env: Some("SORITE_TEST_KEY_THAT_IS_NOT_SET".into()),
        })
        .unwrap_err();
        assert!(matches!(missing, AiError::NotConfigured(_)));
        let bad_url = OpenAiCompatibleProvider::from_config(OpenAiCompatibleConfig {
            base_url: "ftp://x".into(),
            model: "m".into(),
            api_key_env: None,
        });
        assert!(bad_url.is_err());
    }
}
