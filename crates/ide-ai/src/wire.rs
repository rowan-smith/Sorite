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
use crate::model::{ModelCapabilities, ModelRequest};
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
    body.insert("messages".into(), json!(request.chat_messages()));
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
    let messages: Vec<Value> = request
        .messages
        .iter()
        .map(|m| json!({ "role": m.role, "content": m.content }))
        .collect();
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
