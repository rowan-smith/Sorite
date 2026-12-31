//! Provider-neutral request and stream types.
//!
//! Adapters translate a [`ModelRequest`] into their wire format (see
//! [`crate::wire`]) and their streams into [`StreamEvent`]s, so the rest of
//! the application never sees a provider's SSE or tool-call schema.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::{AiError, ChatMessage};

/// A tool the model may call. The schema is sent as given; arguments that
/// come back are checked against its declared name and must be a JSON
/// object (see [`ToolAssembler`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// Everything one model call sends, before provider serialization.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModelRequest {
    pub system: Option<String>,
    /// `user` and `assistant` turns, oldest first.
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolSpec>,
    /// Upper bound on generated tokens. Required by some providers
    /// (Anthropic); sent to others only when set.
    pub max_output_tokens: Option<u32>,
    /// Tool-use turns after `messages` (agent runs), oldest first.
    pub exchanges: Vec<Exchange>,
}

/// One step of a tool-using conversation, after the opening messages.
#[derive(Debug, Clone, PartialEq)]
pub enum Exchange {
    /// The model's earlier answer: its text and the tool calls it made.
    Assistant {
        text: String,
        tool_calls: Vec<ToolCall>,
    },
    /// Results for the previous answer's tool calls.
    ToolResults(Vec<ToolResult>),
    /// A user message (for example a decision on a proposal).
    User(String),
}

/// What a tool returned, as sent back to the model. Always data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResult {
    pub call_id: String,
    pub content: String,
    pub is_error: bool,
}

impl ModelRequest {
    /// Split a chat-style message list: `system` messages become the
    /// system prompt.
    pub fn from_messages(messages: Vec<ChatMessage>) -> Self {
        let mut system: Vec<String> = Vec::new();
        let mut rest = Vec::new();
        for message in messages {
            if message.role == "system" {
                system.push(message.content);
            } else {
                rest.push(message);
            }
        }
        Self {
            system: (!system.is_empty()).then(|| system.join("\n\n")),
            messages: rest,
            tools: Vec::new(),
            max_output_tokens: None,
            exchanges: Vec::new(),
        }
    }

    /// The request as a chat message list (system first), for providers
    /// that take one.
    pub fn chat_messages(&self) -> Vec<ChatMessage> {
        let mut out = Vec::with_capacity(self.messages.len() + 1);
        if let Some(system) = &self.system {
            out.push(ChatMessage {
                role: "system",
                content: system.clone(),
            });
        }
        out.extend(self.messages.iter().cloned());
        out
    }
}

/// A complete, validated tool call.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Always a JSON object.
    pub arguments: Value,
}

/// A token count and where it came from. Estimates are never shown as
/// actual counts, and unknown counts are never invented.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Count {
    /// Reported by the provider.
    Actual(u64),
    /// Computed locally with [`crate::context::estimate_tokens`].
    Estimated(u64),
    #[default]
    Unknown,
}

impl Count {
    pub fn label(self) -> String {
        match self {
            Count::Actual(n) => n.to_string(),
            Count::Estimated(n) => format!("~{n} (estimate)"),
            Count::Unknown => "unknown".into(),
        }
    }

    pub fn actual(self) -> Option<u64> {
        match self {
            Count::Actual(n) => Some(n),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    pub input: Count,
    pub output: Count,
    /// The part of `input` the provider read from its own prompt cache.
    /// Only what it reported: never an estimate.
    pub cached: Count,
}

impl Usage {
    /// Cost in millionths of the pricing currency, only when both counts
    /// were reported by the provider and the user configured prices. Input
    /// from a prompt cache counts in full: prices for it are not
    /// configured, so the real cost can be lower (or slightly higher where
    /// a provider charges for filling its cache).
    pub fn cost_micros(&self, pricing: Option<&Pricing>) -> Option<u64> {
        let pricing = pricing?;
        let input = self.input.actual()?;
        let output = self.output.actual()?;
        // micros per million tokens × tokens / 1e6.
        let total = u128::from(input) * u128::from(pricing.input_micros_per_mtok)
            + u128::from(output) * u128::from(pricing.output_micros_per_mtok);
        u64::try_from(total / 1_000_000).ok()
    }

    pub fn summary(&self, pricing: Option<&Pricing>) -> String {
        let mut text = format!(
            "tokens in {}, out {}",
            self.input.label(),
            self.output.label()
        );
        match self.cost_micros(pricing) {
            Some(micros) => {
                let currency = pricing.map_or("", |p| p.currency.as_str());
                text.push_str(&format!(
                    ", cost {}.{:06} {currency}",
                    micros / 1_000_000,
                    micros % 1_000_000
                ));
            }
            None if pricing.is_some() => text.push_str(", cost unknown (usage not reported)"),
            None => {}
        }
        text
    }
}

/// Prices the user configured for a model. Nothing is priced by default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pricing {
    /// Millionths of `currency` per million input tokens.
    pub input_micros_per_mtok: u64,
    pub output_micros_per_mtok: u64,
    pub currency: String,
}

impl Pricing {
    /// From decimal prices per million tokens (for example `3.0`).
    pub fn per_million(input: f64, output: f64, currency: &str) -> Result<Self, AiError> {
        let micros = |value: f64| {
            if value.is_finite() && (0.0..=1_000_000.0).contains(&value) {
                Ok((value * 1_000_000.0).round() as u64)
            } else {
                Err(AiError::NotConfigured(format!("invalid price {value}")))
            }
        };
        Ok(Self {
            input_micros_per_mtok: micros(input)?,
            output_micros_per_mtok: micros(output)?,
            currency: currency.to_owned(),
        })
    }
}

/// Why generation stopped, normalized across providers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    EndTurn,
    MaxTokens,
    ToolUse,
    StopSequence,
    ContentFilter,
    Refusal,
    /// A provider value with no normalized meaning, kept verbatim.
    Other(String),
}

impl StopReason {
    pub fn from_openai(reason: &str) -> Self {
        match reason {
            "stop" => StopReason::EndTurn,
            "length" => StopReason::MaxTokens,
            "tool_calls" | "function_call" => StopReason::ToolUse,
            "content_filter" => StopReason::ContentFilter,
            other => StopReason::Other(other.to_owned()),
        }
    }

    pub fn from_anthropic(reason: &str) -> Self {
        match reason {
            "end_turn" => StopReason::EndTurn,
            "max_tokens" | "model_context_window_exceeded" => StopReason::MaxTokens,
            "tool_use" => StopReason::ToolUse,
            "stop_sequence" => StopReason::StopSequence,
            "refusal" => StopReason::Refusal,
            other => StopReason::Other(other.to_owned()),
        }
    }

    pub fn label(&self) -> &str {
        match self {
            StopReason::EndTurn => "finished",
            StopReason::MaxTokens => "stopped at the output limit",
            StopReason::ToolUse => "asked to use a tool",
            StopReason::StopSequence => "reached a stop sequence",
            StopReason::ContentFilter => "stopped by the provider's content filter",
            StopReason::Refusal => "declined by the provider",
            StopReason::Other(other) => other,
        }
    }
}

/// One normalized stream event.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    Text(String),
    /// Emitted once its fragments are complete and valid.
    ToolCall(ToolCall),
    Usage(Usage),
    Stop(StopReason),
}

/// What a model supports, as configured or discovered. Requests needing
/// a capability the model lacks are refused before sending; nothing falls
/// back to another model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModelCapabilities {
    pub tools: bool,
    pub structured_output: bool,
    /// The provider reports token usage in the stream (OpenAI-shaped
    /// servers only when asked with `stream_options.include_usage`).
    pub usage: bool,
    pub context_tokens: Option<u64>,
    pub output_tokens: Option<u32>,
}

/// Bounds on tool-call assembly.
pub const MAX_TOOL_CALLS: usize = 16;
pub const MAX_TOOL_ARGUMENT_BYTES: usize = 256 * 1024;

/// Assembles tool calls from streamed fragments.
///
/// Fragments are keyed by the provider's index. A call is valid only if it
/// has an id, a name the request declared, and arguments that parse to a
/// JSON object; anything else fails the stream with a protocol error rather
/// than handing a partial call to the application.
#[derive(Debug, Default)]
pub struct ToolAssembler {
    declared: Vec<String>,
    parts: BTreeMap<u64, Partial>,
    done: usize,
}

#[derive(Debug, Default)]
struct Partial {
    id: String,
    name: String,
    arguments: String,
}

impl ToolAssembler {
    pub fn new(tools: &[ToolSpec]) -> Self {
        Self {
            declared: tools.iter().map(|t| t.name.clone()).collect(),
            parts: BTreeMap::new(),
            done: 0,
        }
    }

    /// Add a fragment. `id` and `name` may arrive in any fragment;
    /// `arguments` fragments are appended in order.
    pub fn fragment(
        &mut self,
        index: u64,
        id: Option<&str>,
        name: Option<&str>,
        arguments: &str,
    ) -> Result<(), AiError> {
        if !self.parts.contains_key(&index) && self.parts.len() + self.done >= MAX_TOOL_CALLS {
            return Err(AiError::Protocol(format!(
                "more than {MAX_TOOL_CALLS} tool calls in one response"
            )));
        }
        let part = self.parts.entry(index).or_default();
        if let Some(id) = id.filter(|s| !s.is_empty()) {
            part.id = id.to_owned();
        }
        if let Some(name) = name.filter(|s| !s.is_empty()) {
            if !part.name.is_empty() && part.name != name {
                return Err(AiError::Protocol("a tool call changed its name".into()));
            }
            part.name = name.to_owned();
        }
        if part.arguments.len() + arguments.len() > MAX_TOOL_ARGUMENT_BYTES {
            return Err(AiError::Protocol(format!(
                "tool call arguments exceeded {MAX_TOOL_ARGUMENT_BYTES} bytes"
            )));
        }
        part.arguments.push_str(arguments);
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// Finish the call at `index` (Anthropic: at `content_block_stop`).
    pub fn finish(&mut self, index: u64) -> Result<Option<ToolCall>, AiError> {
        match self.parts.remove(&index) {
            Some(part) => {
                self.done += 1;
                self.validate(part).map(Some)
            }
            None => Ok(None),
        }
    }

    /// Finish every pending call in index order (OpenAI: at the finish
    /// reason or the end of the stream).
    pub fn finish_all(&mut self) -> Result<Vec<ToolCall>, AiError> {
        let parts = std::mem::take(&mut self.parts);
        self.done += parts.len();
        parts.into_values().map(|p| self.validate(p)).collect()
    }

    fn validate(&self, part: Partial) -> Result<ToolCall, AiError> {
        if part.id.is_empty() || part.id.len() > 256 {
            return Err(AiError::Protocol("a tool call has no valid id".into()));
        }
        let name_ok = !part.name.is_empty()
            && part.name.len() <= 64
            && part
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
        if !name_ok {
            return Err(AiError::Protocol("a tool call has an invalid name".into()));
        }
        if !self.declared.contains(&part.name) {
            return Err(AiError::Protocol(format!(
                "the model called `{}`, which the request did not offer",
                part.name
            )));
        }
        let text = part.arguments.trim();
        let arguments = if text.is_empty() {
            Value::Object(serde_json::Map::new())
        } else {
            serde_json::from_str::<Value>(text).map_err(|e| {
                AiError::Protocol(format!(
                    "tool call `{}` has invalid JSON arguments: {e}",
                    part.name
                ))
            })?
        };
        if !arguments.is_object() {
            return Err(AiError::Protocol(format!(
                "tool call `{}` arguments are not a JSON object",
                part.name
            )));
        }
        Ok(ToolCall {
            id: part.id,
            name: part.name,
            arguments,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tools() -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "read_file".into(),
            description: "Read a file".into(),
            input_schema: json!({"type": "object"}),
        }]
    }

    #[test]
    fn assembles_fragments_in_order_and_validates() {
        let mut tools_in = ToolAssembler::new(&tools());
        tools_in
            .fragment(0, Some("call_1"), Some("read_file"), "{\"pa")
            .unwrap();
        tools_in.fragment(0, None, None, "th\":\"a.rs\"}").unwrap();
        let calls = tools_in.finish_all().unwrap();
        assert_eq!(calls[0].arguments, json!({"path": "a.rs"}));

        let mut bad = ToolAssembler::new(&tools());
        bad.fragment(0, Some("c"), Some("read_file"), "{\"path\":")
            .unwrap();
        assert!(
            matches!(bad.finish_all(), Err(AiError::Protocol(m)) if m.contains("invalid JSON"))
        );

        let mut undeclared = ToolAssembler::new(&tools());
        undeclared
            .fragment(0, Some("c"), Some("rm_rf"), "{}")
            .unwrap();
        assert!(
            matches!(undeclared.finish_all(), Err(AiError::Protocol(m)) if m.contains("did not offer"))
        );

        let mut array = ToolAssembler::new(&tools());
        array
            .fragment(0, Some("c"), Some("read_file"), "[1]")
            .unwrap();
        assert!(array.finish_all().is_err());
    }

    #[test]
    fn tool_calls_are_bounded() {
        let mut big = ToolAssembler::new(&tools());
        let chunk = "x".repeat(MAX_TOOL_ARGUMENT_BYTES / 2 + 1);
        big.fragment(0, Some("c"), Some("read_file"), &chunk)
            .unwrap();
        assert!(big.fragment(0, None, None, &chunk).is_err());

        let mut many = ToolAssembler::new(&tools());
        for i in 0..MAX_TOOL_CALLS as u64 {
            many.fragment(i, Some("c"), Some("read_file"), "{}")
                .unwrap();
        }
        assert!(
            many.fragment(99, Some("c"), Some("read_file"), "{}")
                .is_err()
        );
    }

    #[test]
    fn cost_needs_actual_usage_and_configured_prices() {
        let pricing = Pricing::per_million(3.0, 15.0, "USD").unwrap();
        let actual = Usage {
            input: Count::Actual(1_000_000),
            output: Count::Actual(100_000),
            cached: Count::Unknown,
        };
        assert_eq!(actual.cost_micros(Some(&pricing)), Some(4_500_000));
        assert_eq!(actual.cost_micros(None), None);
        let estimated = Usage {
            input: Count::Estimated(10),
            output: Count::Unknown,
            cached: Count::Unknown,
        };
        assert_eq!(estimated.cost_micros(Some(&pricing)), None);
        assert!(estimated.summary(Some(&pricing)).contains("cost unknown"));
        assert!(estimated.summary(None).contains("~10 (estimate)"));
    }
}
