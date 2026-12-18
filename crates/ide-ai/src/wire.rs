//! Request bodies, as sent.
//!
//! One pure function per wire format. The preview shows the string these
//! return and the adapter sends the same string, so what the user approved
//! is byte for byte what leaves the machine.
//!
//! Verified against the providers' documentation (December 2026):
//! - OpenAI Chat Completions: `POST {base}/chat/completions`, `stream`,
//!   `stream_options.include_usage`, `max_completion_tokens`, function
//!   `tools`. OpenAI-compatible and local servers (Ollama, LM Studio) take
//!   the same shape but the older `max_tokens`.
//! - Anthropic Messages: `POST {base}/messages`, top-level `system`,
//!   required `max_tokens`, `tools` with `input_schema`. No sampling
//!   parameters are sent (API version 2026-10-21 rejects them).

use serde_json::{Map, Value, json};

use crate::AiError;
use crate::model::{Exchange, ModelCapabilities, ModelRequest};
use crate::registry::ProviderKind;

/// The exact JSON body for `request` to `model` at a provider of `kind`.
pub fn body(
    kind: ProviderKind,
    model: &str,
    capabilities: &ModelCapabilities,
    request: &ModelRequest,
) -> Result<String, AiError> {
    if !request.tools.is_empty() && !capabilities.tools {
        return Err(AiError::NotConfigured(format!(
            "model `{model}` is not configured for tool calls"
        )));
    }
    let value = match kind {
        ProviderKind::Anthropic => anthropic(model, request)?,
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible | ProviderKind::Local => {
            openai(kind, model, capabilities, request)
        }
    };
    serde_json::to_string(&value).map_err(|e| AiError::Protocol(e.to_string()))
}

fn openai(
    kind: ProviderKind,
    model: &str,
    capabilities: &ModelCapabilities,
    request: &ModelRequest,
) -> Value {
    let mut body = Map::new();
    body.insert("model".into(), json!(model));
    let mut messages: Vec<Value> = request
        .chat_messages()
        .iter()
        .map(|m| json!({ "role": m.role, "content": m.content }))
        .collect();
    for exchange in &request.exchanges {
        match exchange {
            Exchange::Assistant { text, tool_calls } => {
                let mut message = Map::new();
                message.insert("role".into(), json!("assistant"));
                message.insert(
                    "content".into(),
                    if text.is_empty() {
                        Value::Null
                    } else {
                        json!(text)
                    },
                );
                if !tool_calls.is_empty() {
                    let calls: Vec<Value> = tool_calls
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c.id,
                                "type": "function",
                                "function": {"name": c.name, "arguments": c.arguments.to_string()},
                            })
                        })
                        .collect();
                    message.insert("tool_calls".into(), Value::Array(calls));
                }
                messages.push(Value::Object(message));
            }
            Exchange::ToolResults(results) => {
                for r in results {
                    messages.push(json!({
                        "role": "tool",
                        "tool_call_id": r.call_id,
                        "content": r.content,
                    }));
                }
            }
            Exchange::User(text) => messages.push(json!({ "role": "user", "content": text })),
        }
    }
    body.insert("messages".into(), Value::Array(messages));
    body.insert("stream".into(), json!(true));
    if capabilities.usage {
        body.insert("stream_options".into(), json!({ "include_usage": true }));
    }
    if let Some(max) = request.max_output_tokens {
        let key = if kind == ProviderKind::OpenAi {
            "max_completion_tokens"
        } else {
            "max_tokens"
        };
        body.insert(key.into(), json!(max));
    }
    if !request.tools.is_empty() {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.input_schema,
                    }
                })
            })
            .collect();
        body.insert("tools".into(), Value::Array(tools));
    }
    Value::Object(body)
}

fn anthropic(model: &str, request: &ModelRequest) -> Result<Value, AiError> {
    let max_tokens = request.max_output_tokens.ok_or_else(|| {
        AiError::NotConfigured(format!(
            "Anthropic requires an output limit; set max_output_tokens for model `{model}`"
        ))
    })?;
    let mut body = Map::new();
    body.insert("model".into(), json!(model));
    body.insert("max_tokens".into(), json!(max_tokens));
    body.insert("stream".into(), json!(true));
    if let Some(system) = &request.system {
        body.insert("system".into(), json!(system));
    }
    let mut messages: Vec<Value> = request
        .messages
        .iter()
        .map(|m| json!({ "role": m.role, "content": m.content }))
        .collect();
    // Anthropic alternates roles: a user turn that follows tool results is
    // added to the same message as another content block.
    let mut push = |role: &str, blocks: Vec<Value>| {
        if let Some(last) = messages.last_mut()
            && last["role"] == role
        {
            let content = last["content"].take();
            let mut merged = match content {
                Value::Array(items) => items,
                Value::String(text) => vec![json!({"type": "text", "text": text})],
                _ => Vec::new(),
            };
            merged.extend(blocks);
            last["content"] = Value::Array(merged);
        } else {
            messages.push(json!({ "role": role, "content": blocks }));
        }
    };
    for exchange in &request.exchanges {
        match exchange {
            Exchange::Assistant { text, tool_calls } => {
                let mut blocks = Vec::new();
                if !text.is_empty() {
                    blocks.push(json!({"type": "text", "text": text}));
                }
                for c in tool_calls {
                    blocks.push(json!({
                        "type": "tool_use", "id": c.id, "name": c.name, "input": c.arguments,
                    }));
                }
                push("assistant", blocks);
            }
            Exchange::ToolResults(results) => {
                let blocks = results
                    .iter()
                    .map(|r| {
                        json!({
                            "type": "tool_result",
                            "tool_use_id": r.call_id,
                            "content": r.content,
                            "is_error": r.is_error,
                        })
                    })
                    .collect();
                push("user", blocks);
            }
            Exchange::User(text) => push("user", vec![json!({"type": "text", "text": text})]),
        }
    }
    body.insert("messages".into(), Value::Array(messages));
    if !request.tools.is_empty() {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.input_schema,
                })
            })
            .collect();
        body.insert("tools".into(), Value::Array(tools));
    }
    Ok(Value::Object(body))
}

/// Pretty form of a body for the preview. The compact string from
/// [`body`] is what is sent; this only re-indents it.
pub fn pretty(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| serde_json::to_string_pretty(&v).ok())
        .unwrap_or_else(|| body.to_owned())
}

#[cfg(test)]
mod exchange_tests {
    use super::*;
    use crate::ChatMessage;
    use crate::model::{ToolCall, ToolResult};

    fn with_exchanges() -> ModelRequest {
        ModelRequest {
            system: Some("s".into()),
            messages: vec![ChatMessage {
                role: "user",
                content: "goal".into(),
            }],
            tools: Vec::new(),
            max_output_tokens: Some(100),
            exchanges: vec![
                Exchange::Assistant {
                    text: "reading".into(),
                    tool_calls: vec![ToolCall {
                        id: "c1".into(),
                        name: "sorite__read_range__v1".into(),
                        arguments: json!({"path": "a.rs"}),
                    }],
                },
                Exchange::ToolResults(vec![ToolResult {
                    call_id: "c1".into(),
                    content: "fn a() {}".into(),
                    is_error: false,
                }]),
                Exchange::User("the user rejected the proposal".into()),
            ],
        }
    }

    #[test]
    fn tool_turns_follow_each_wire_format() {
        let caps = ModelCapabilities::default();
        let openai: Value = serde_json::from_str(
            &body(ProviderKind::OpenAi, "m", &caps, &with_exchanges()).unwrap(),
        )
        .unwrap();
        let m = &openai["messages"];
        assert_eq!(m[2]["role"], "assistant");
        assert_eq!(
            m[2]["tool_calls"][0]["function"]["arguments"],
            "{\"path\":\"a.rs\"}"
        );
        assert_eq!(m[3]["role"], "tool");
        assert_eq!(m[3]["tool_call_id"], "c1");
        assert_eq!(m[4]["role"], "user");

        let anthropic: Value = serde_json::from_str(
            &body(ProviderKind::Anthropic, "m", &caps, &with_exchanges()).unwrap(),
        )
        .unwrap();
        let m = anthropic["messages"].as_array().unwrap();
        assert_eq!(m.len(), 3, "roles alternate: {m:?}");
        assert_eq!(m[1]["content"][1]["type"], "tool_use");
        assert_eq!(m[1]["content"][1]["input"]["path"], "a.rs");
        assert_eq!(m[2]["role"], "user");
        assert_eq!(m[2]["content"][0]["type"], "tool_result");
        assert_eq!(m[2]["content"][1]["text"], "the user rejected the proposal");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ChatMessage;
    use crate::model::ToolSpec;

    fn request() -> ModelRequest {
        ModelRequest {
            system: Some("be brief".into()),
            messages: vec![ChatMessage {
                role: "user",
                content: "hi".into(),
            }],
            tools: Vec::new(),
            max_output_tokens: Some(256),
            exchanges: Vec::new(),
        }
    }

    #[test]
    fn openai_shapes_differ_only_where_the_apis_do() {
        let caps = ModelCapabilities {
            usage: true,
            ..ModelCapabilities::default()
        };
        let official: Value =
            serde_json::from_str(&body(ProviderKind::OpenAi, "m", &caps, &request()).unwrap())
                .unwrap();
        assert_eq!(official["messages"][0]["role"], "system");
        assert_eq!(official["max_completion_tokens"], 256);
        assert_eq!(official["stream_options"]["include_usage"], true);
        let local: Value = serde_json::from_str(
            &body(
                ProviderKind::Local,
                "m",
                &ModelCapabilities::default(),
                &request(),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(local["max_tokens"], 256);
        assert!(local.get("stream_options").is_none());
    }

    #[test]
    fn anthropic_requires_an_output_limit_and_sends_no_sampling() {
        let caps = ModelCapabilities::default();
        let text = body(ProviderKind::Anthropic, "m", &caps, &request()).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["system"], "be brief");
        assert_eq!(value["messages"][0]["role"], "user");
        assert_eq!(value["max_tokens"], 256);
        assert!(value.get("temperature").is_none());
        let mut unbounded = request();
        unbounded.max_output_tokens = None;
        assert!(matches!(
            body(ProviderKind::Anthropic, "m", &caps, &unbounded),
            Err(AiError::NotConfigured(_))
        ));
    }

    #[test]
    fn tools_need_the_capability() {
        let mut with_tools = request();
        with_tools.tools.push(ToolSpec {
            name: "t".into(),
            description: "d".into(),
            input_schema: json!({"type": "object"}),
        });
        assert!(
            body(
                ProviderKind::OpenAi,
                "m",
                &ModelCapabilities::default(),
                &with_tools
            )
            .is_err()
        );
        let caps = ModelCapabilities {
            tools: true,
            ..ModelCapabilities::default()
        };
        let value: Value =
            serde_json::from_str(&body(ProviderKind::Anthropic, "m", &caps, &with_tools).unwrap())
                .unwrap();
        assert_eq!(value["tools"][0]["input_schema"]["type"], "object");
    }
}
