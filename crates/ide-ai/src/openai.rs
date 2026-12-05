//! Adapter for servers implementing the OpenAI Chat Completions API
//! (`POST {base_url}/chat/completions` with `stream: true`, Server-Sent
//! Events whose `data:` lines carry `choices[0].delta.content`, terminated
//! by `data: [DONE]`). Hosted services and local servers such as Ollama or
//! LM Studio expose this shape.

use std::io::{BufRead, BufReader};
use std::time::Duration;

use serde_json::{Value, json};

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

pub struct OpenAiCompatibleProvider {
    config: OpenAiCompatibleConfig,
    api_key: Option<String>,
    agent: ureq::Agent,
}

impl std::fmt::Debug for OpenAiCompatibleProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print the key.
        f.debug_struct("OpenAiCompatibleProvider")
            .field("config", &self.config)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl OpenAiCompatibleProvider {
    /// Build a provider, reading the key from the configured environment
    /// variable. No network traffic happens here.
    pub fn from_config(config: OpenAiCompatibleConfig) -> Result<Self, AiError> {
        if !(config.base_url.starts_with("https://") || config.base_url.starts_with("http://")) {
            return Err(AiError::NotConfigured(
                "base_url must start with http:// or https://".into(),
            ));
        }
        if config.model.trim().is_empty() {
            return Err(AiError::NotConfigured("model is empty".into()));
        }
        let api_key = match &config.api_key_env {
            Some(var) => Some(std::env::var(var).map_err(|_| {
                AiError::NotConfigured(format!("environment variable `{var}` is not set"))
            })?),
            None => None,
        };
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .build()
            .new_agent();
        Ok(Self {
            config,
            api_key,
            agent,
        })
    }

    fn endpoint(&self) -> String {
        format!(
            "{}/chat/completions",
            self.config.base_url.trim_end_matches('/')
        )
    }
}

impl AiProvider for OpenAiCompatibleProvider {
    fn describe(&self) -> ProviderDescription {
        ProviderDescription {
            name: "OpenAI-compatible".into(),
            endpoint: self.endpoint(),
            model: self.config.model.clone(),
        }
    }

    fn stream(
        &self,
        messages: &[ChatMessage],
        cancel: &CancelToken,
        on_chunk: &mut dyn FnMut(&str),
    ) -> Result<(), AiError> {
        let body = json!({ "model": self.config.model, "messages": messages, "stream": true });
        let mut request = self
            .agent
            .post(self.endpoint())
            .header("Accept", "text/event-stream");
        if let Some(key) = &self.api_key {
            request = request.header("Authorization", format!("Bearer {key}"));
        }
        let response = request
            .send_json(body)
            .map_err(|err| AiError::Network(err.to_string()))?;
        let status = response.status().as_u16();
        let mut reader = BufReader::new(response.into_body().into_reader());
        if !(200..300).contains(&status) {
            let mut text = String::new();
            let _ = std::io::Read::read_to_string(&mut reader.take_limited(), &mut text);
            let message = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
                .unwrap_or_else(|| text.chars().take(200).collect());
            return Err(AiError::Http { status, message });
        }

        let mut line = String::new();
        loop {
            if cancel.is_cancelled() {
                return Err(AiError::Cancelled);
            }
            line.clear();
            let read = reader
                .read_line(&mut line)
                .map_err(|err| AiError::Network(err.to_string()))?;
            if read == 0 {
                return Err(AiError::Protocol("stream ended without [DONE]".into()));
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
                return Err(AiError::Protocol(message.to_owned()));
            }
            if let Some(content) = value["choices"][0]["delta"]["content"].as_str()
                && !content.is_empty()
            {
                on_chunk(content);
            }
        }
    }
}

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
