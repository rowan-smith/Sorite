//! Adapter for servers implementing the OpenAI Chat Completions API
//! (`POST {base_url}/chat/completions` with `stream: true`, Server-Sent
//! Events whose `data:` lines carry `choices[0].delta.content`, terminated
//! by `data: [DONE]`). Hosted services and local servers such as Ollama or
//! LM Studio expose this shape.

use std::io::{BufRead, BufReader};
use std::time::Duration;

use serde_json::{Value, json};

use crate::endpoint::{Endpoint, Secret, SecretSource, process_env};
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

#[derive(Debug)]
pub struct OpenAiCompatibleProvider {
    endpoint: Endpoint,
    model: String,
    secret: Option<Secret>,
    timeouts: Timeouts,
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
        })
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

    /// One agent per request, so cancelling can shut down exactly this
    /// request's connection. Redirects are never followed.
    fn agent(&self) -> ureq::Agent {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .https_only(!self.endpoint.is_loopback())
            .timeout_connect(Some(self.timeouts.connect))
            .timeout_recv_response(Some(self.timeouts.response))
            .timeout_per_read(Some(self.timeouts.per_read))
            .build()
            .new_agent()
    }

    fn scrub(&self, text: String) -> String {
        match &self.secret {
            Some(secret) => secret.scrub(&text),
            None => text,
        }
    }
}

impl AiProvider for OpenAiCompatibleProvider {
    fn describe(&self) -> ProviderDescription {
        ProviderDescription {
            name: "OpenAI-compatible".into(),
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
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        let body = json!({ "model": self.model, "messages": messages, "stream": true });
        let agent = self.agent();
        // Cancelling closes the socket, so a blocked connect, header wait or
        // body read returns at once instead of waiting for a timeout.
        let shutdown = agent.clone();
        cancel.on_cancel(move || shutdown.shutdown());
        let mut request = agent.post(self.url()).header("Accept", "text/event-stream");
        if let Some(secret) = &self.secret {
            request = request.header("Authorization", format!("Bearer {}", secret.expose()));
        }
        let network = |err: &dyn std::fmt::Display| {
            if cancel.is_cancelled() {
                AiError::Cancelled
            } else {
                AiError::Network(self.scrub(err.to_string()))
            }
        };
        let response = request.send_json(body).map_err(|err| network(&err))?;
        let status = response.status().as_u16();
        if (300..400).contains(&status) {
            return Err(AiError::Http {
                status,
                message: "the provider redirected the request; redirects are not followed".into(),
            });
        }
        let mut reader = BufReader::new(response.into_body().into_reader());
        if !(200..300).contains(&status) {
            let mut text = String::new();
            let _ = std::io::Read::read_to_string(&mut reader.take_limited(), &mut text);
            let message = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
                .unwrap_or_else(|| text.chars().take(200).collect());
            return Err(AiError::Http {
                status,
                message: self.scrub(message),
            });
        }

        let mut line = String::new();
        let mut total = 0usize;
        loop {
            if cancel.is_cancelled() {
                return Err(AiError::Cancelled);
            }
            line.clear();
            // Bounded: a server that never sends a newline cannot make us
            // buffer without limit.
            let read = std::io::Read::take(&mut reader, MAX_EVENT_LINE_BYTES as u64 + 1)
                .read_line(&mut line)
                .map_err(|err| network(&err))?;
            if read == 0 {
                return Err(AiError::Protocol("stream ended without [DONE]".into()));
            }
            if read > MAX_EVENT_LINE_BYTES
                || (read == MAX_EVENT_LINE_BYTES && !line.ends_with('\n'))
            {
                return Err(AiError::Protocol(format!(
                    "event line too long (over {MAX_EVENT_LINE_BYTES} bytes)"
                )));
            }
            total = total.saturating_add(read);
            if total > MAX_STREAM_BYTES {
                return Err(AiError::Protocol(format!(
                    "response stream exceeded {MAX_STREAM_BYTES} bytes"
                )));
            }
            let Some(data) = line.trim_end().strip_prefix("data:") else {
                continue; // comments, event names, blank separators
            };
            let data = data.trim();
            if data == "[DONE]" {
                return Ok(());
            }
            let value: Value = serde_json::from_str(data)
                .map_err(|err| AiError::Protocol(format!("invalid event: {err}")))?;
            if let Some(message) = value["error"]["message"].as_str() {
                return Err(AiError::Protocol(self.scrub(message.to_owned())));
            }
            if let Some(content) = value["choices"][0]["delta"]["content"].as_str()
                && !content.is_empty()
            {
                on_chunk(content);
            }
        }
    }
}

/// Longest single server-sent-events line accepted.
pub const MAX_EVENT_LINE_BYTES: usize = 64 * 1024;
/// Total bytes accepted from one streaming response, including framing.
pub const MAX_STREAM_BYTES: usize = 8 * 1024 * 1024;

trait TakeLimited: std::io::Read + Sized {
    fn take_limited(self) -> std::io::Take<Self> {
        self.take(16 * 1024)
    }
}

impl<R: std::io::Read> TakeLimited for R {}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(
            err,
            AiError::Http {
                status: 401,
                message: "bad key given".into()
            }
        );
    }

    #[test]
    fn configuration_is_validated_without_network() {
        let missing = OpenAiCompatibleProvider::from_config(OpenAiCompatibleConfig {
            base_url: "https://example.invalid/v1".into(),
            model: "m".into(),
            api_key_env: Some("AXIOM_TEST_KEY_THAT_IS_NOT_SET".into()),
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
