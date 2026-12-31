//! Adapter for the Anthropic Messages API with streaming
//! (`POST {base}/messages`, `stream: true`).
//!
//! The stream is a sequence of typed events: `message_start` (input token
//! usage), per content block `content_block_start` / `content_block_delta`
//! / `content_block_stop`, then `message_delta` (stop reason and
//! cumulative output usage) and `message_stop`. `ping` events and event
//! types this adapter does not know are skipped, as the API asks; an
//! `error` event fails the request. Text deltas become text, tool-use
//! blocks are assembled from `input_json_delta` fragments, and thinking
//! deltas are not shown.
//!
//! Authentication is the `x-api-key` header with the `anthropic-version`
//! header, which is configurable (default [`DEFAULT_API_VERSION`]).

use crate::endpoint::{Endpoint, Secret};
use crate::http;
use crate::model::{
    Count, ModelCapabilities, ModelRequest, StopReason, StreamEvent, ToolAssembler, Usage,
};
use crate::openai::Timeouts;
use crate::registry::ProviderKind;
use crate::wire;
use crate::{AiError, AiProvider, CancelToken, ChatMessage, ProviderDescription};

/// The API version sent unless the provider configuration names another.
pub const DEFAULT_API_VERSION: &str = "2026-10-21";

#[derive(Debug)]
pub struct AnthropicProvider {
    endpoint: Endpoint,
    model: String,
    secret: Secret,
    version: String,
    timeouts: Timeouts,
    capabilities: ModelCapabilities,
}

impl AnthropicProvider {
    /// No network traffic happens here.
    pub fn new(
        endpoint: Endpoint,
        model: &str,
        secret: Option<Secret>,
        version: Option<&str>,
        capabilities: ModelCapabilities,
    ) -> Result<Self, AiError> {
        if model.trim().is_empty() {
            return Err(AiError::NotConfigured("model is empty".into()));
        }
        let secret = secret.ok_or_else(|| {
            AiError::NotConfigured(
                "the Anthropic API needs an API key (api_key_env or api_key_store)".into(),
            )
        })?;
        let version = version.unwrap_or(DEFAULT_API_VERSION);
        if version.is_empty()
            || version.len() > 32
            || !version
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(AiError::NotConfigured(format!(
                "invalid anthropic api_version `{version}`"
            )));
        }
        Ok(Self {
            endpoint,
            model: model.to_owned(),
            secret,
            version: version.to_owned(),
            timeouts: Timeouts::default(),
            capabilities,
        })
    }

    pub fn with_timeouts(mut self, timeouts: Timeouts) -> Self {
        self.timeouts = timeouts;
        self
    }

    fn url(&self) -> String {
        self.endpoint.join("messages")
    }
}

impl AiProvider for AnthropicProvider {
    fn describe(&self) -> ProviderDescription {
        ProviderDescription {
            name: "Anthropic".into(),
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
        let mut request = ModelRequest::from_messages(messages.to_vec());
        request.max_output_tokens = self.capabilities.output_tokens;
        self.stream_events(&request, cancel, &mut |event| {
            if let StreamEvent::Text(text) = event {
                on_chunk(&text);
            }
        })
    }

    fn request_body(&self, request: &ModelRequest) -> Result<String, AiError> {
        wire::body(
            ProviderKind::Anthropic,
            &self.model,
            &self.capabilities,
            request,
        )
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
        let secret = Some(&self.secret);
        let outgoing = http::request(
            ide_process::outbound::Method::Post,
            &self.endpoint,
            &self.url(),
            self.timeouts,
        )
        .header("Accept", "text/event-stream")
        .header("Content-Type", "application/json")
        .header("x-api-key", self.secret.expose())
        .header("anthropic-version", self.version.clone());
        let response = http::send(outgoing, Some(body.as_bytes()), cancel, secret)?;
        let status = response.status();
        let mut reader = response.into_reader();
        if !(200..300).contains(&status) {
            let text = http::read_error_body(&mut reader);
            return Err(http::status_error(status, &text, secret));
        }

        let mut sse = http::SseReader::new(reader);
        let mut tools = ToolAssembler::new(&request.tools);
        let mut usage = Usage::default();
        let mut stop: Option<StopReason> = None;
        let mut started = false;
        loop {
            let Some(line) = sse.next_line(cancel, secret)? else {
                return Err(AiError::Protocol("stream ended before message_stop".into()));
            };
            let http::SseLine::Data(data) = line else {
                continue; // `event:` names repeat the data's `type`
            };
            let value = http::parse_event(data)?;
            let kind = value["type"].as_str().unwrap_or_default();
            if kind != "ping" && kind != "error" && kind != "message_start" && !started {
                return Err(AiError::Protocol(format!(
                    "`{kind}` arrived before message_start"
                )));
            }
            match kind {
                "message_start" => {
                    started = true;
                    let reported = &value["message"]["usage"];
                    if let Some(input) = reported["input_tokens"].as_u64() {
                        // Cached prompt tokens are billed input too.
                        let cached = reported["cache_creation_input_tokens"]
                            .as_u64()
                            .unwrap_or(0)
                            + reported["cache_read_input_tokens"].as_u64().unwrap_or(0);
                        usage.input = Count::Actual(input + cached);
                        usage.cached = reported["cache_read_input_tokens"]
                            .as_u64()
                            .map_or(Count::Unknown, Count::Actual);
                    }
                    if let Some(output) = reported["output_tokens"].as_u64() {
                        usage.output = Count::Actual(output);
                    }
                }
                "content_block_start" => {
                    let index = block_index(&value)?;
                    let block = &value["content_block"];
                    match block["type"].as_str() {
                        Some("tool_use") => {
                            tools.fragment(
                                index,
                                block["id"].as_str(),
                                block["name"].as_str(),
                                "",
                            )?;
                        }
                        Some("text") => {
                            if let Some(text) = block["text"].as_str()
                                && !text.is_empty()
                            {
                                on_event(StreamEvent::Text(text.to_owned()));
                            }
                        }
                        _ => {} // thinking and server-tool blocks are not shown
                    }
                }
                "content_block_delta" => {
                    let index = block_index(&value)?;
                    let delta = &value["delta"];
                    match delta["type"].as_str() {
                        Some("text_delta") => {
                            if let Some(text) = delta["text"].as_str()
                                && !text.is_empty()
                            {
                                on_event(StreamEvent::Text(text.to_owned()));
                            }
                        }
                        Some("input_json_delta") => {
                            tools.fragment(
                                index,
                                None,
                                None,
                                delta["partial_json"].as_str().unwrap_or_default(),
                            )?;
                        }
                        _ => {} // thinking_delta, signature_delta, future kinds
                    }
                }
                "content_block_stop" => {
                    if let Some(call) = tools.finish(block_index(&value)?)? {
                        on_event(StreamEvent::ToolCall(call));
                    }
                }
                "message_delta" => {
                    if let Some(reason) = value["delta"]["stop_reason"].as_str() {
                        stop = Some(StopReason::from_anthropic(reason));
                    }
                    // Cumulative, so the last one is the total.
                    if let Some(output) = value["usage"]["output_tokens"].as_u64() {
                        usage.output = Count::Actual(output);
                    }
                }
                "message_stop" => {
                    if !tools.is_empty() {
                        return Err(AiError::Protocol(
                            "a tool call block was never closed".into(),
                        ));
                    }
                    on_event(StreamEvent::Usage(usage));
                    if let Some(stop) = stop {
                        on_event(StreamEvent::Stop(stop));
                    }
                    return Ok(());
                }
                "error" => {
                    let kind = value["error"]["type"].as_str().unwrap_or_default();
                    let message = http::scrub(
                        secret,
                        value["error"]["message"]
                            .as_str()
                            .unwrap_or("the provider reported an error")
                            .to_owned(),
                    );
                    return Err(match http::classify(0, kind, message) {
                        AiError::Http { message, .. } => AiError::Protocol(message),
                        other => other,
                    });
                }
                _ => {} // ping and event types added later
            }
        }
    }
}

fn block_index(value: &serde_json::Value) -> Result<u64, AiError> {
    value["index"]
        .as_u64()
        .ok_or_else(|| AiError::Protocol("a content block event has no index".into()))
}
