//! The interoperability seam (PF-015, ADR 0056).
//!
//! An interoperability adapter maps a foreign protocol onto Sorite's
//! registries in one of three roles:
//!
//! - **model provider**: a [`crate::providers::ModelProviderEntry`] with
//!   origin External (a new wire format);
//! - **external tool source**: [`ExternalToolSource`], offering tools a run
//!   may call;
//! - **external agent**: [`ExternalAgent`], a driver that asks the host for
//!   tool calls and proposes changes.
//!
//! No protocol is chosen here. The traits carry plain data only: an
//! adapter never receives a handle to the core, a caller identity, a grant
//! or an approval. It cannot name its own caller, origin or class: the
//! host establishes identity when it registers the adapter and when it
//! starts a run, and every request an adapter makes is checked as that
//! identity. Everything an adapter returns is untrusted data.
//!
//! Every method is called on the owner thread and must not block: work
//! happens elsewhere and results are collected by polling. The host does
//! not rely on that: it runs every adapter it registers on its own thread
//! behind bounded channels ([`crate::isolation`]).

use serde_json::Value;

/// Longest tool description kept (longer ones are cut).
pub const MAX_DESCRIPTION_CHARS: usize = 1024;
/// Largest tool input schema accepted.
pub const MAX_SCHEMA_BYTES: usize = 16 * 1024;
/// Most tools one source may offer.
pub const MAX_TOOLS_PER_SOURCE: usize = 64;
/// Largest result kept from an external tool or sent to an external agent.
pub const MAX_RESULT_BYTES: usize = 32 * 1024;
/// Largest argument object sent to an external tool.
pub const MAX_ARGS_BYTES: usize = 16 * 1024;
/// Requests taken from one external agent per owner-thread turn.
pub const MAX_REQUESTS_PER_TURN: usize = 16;
/// Registered tool sources and external agents, each.
pub const MAX_ADAPTERS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdapterRole {
    ModelProvider,
    ToolSource,
    Agent,
}

/// What an adapter says about itself: a name to show, nothing more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterInfo {
    /// The adapter's id (`publisher.package/name`); checked by the host.
    pub id: String,
    /// Shown to the person; untrusted text.
    pub name: String,
}

/// A tool an external source offers. Its description is untrusted text.
#[derive(Debug, Clone, PartialEq)]
pub struct ExternalTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// A finished external tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalResult {
    pub call: u64,
    pub output: Result<String, String>,
}

/// An external tool source (for example a tool server reached through a
/// protocol chosen later).
pub trait ExternalToolSource: Send {
    fn info(&self) -> AdapterInfo;
    /// The tools offered.
    fn tools(&mut self) -> Vec<ExternalTool>;
    /// Start a call the host has authorised. `args` were validated as a
    /// bounded JSON object; they may hold workspace content the person
    /// allowed to share.
    fn start(&mut self, call: u64, tool: &str, args: &Value) -> Result<(), String>;
    /// Finished calls.
    fn poll(&mut self) -> Vec<ExternalResult>;
    /// Stop a call; a late result for it is discarded by the host.
    fn cancel(&mut self, call: u64);
}

/// What an external agent asks of the host.
#[derive(Debug, Clone, PartialEq)]
pub enum AgentRequest {
    /// Call a registered tool or query by id.
    ToolCall { id: u64, tool: String, args: Value },
    /// Propose a change for the person's review.
    Propose {
        id: u64,
        proposal: ide_contracts::wire::Proposal,
    },
    /// Progress text for the person (untrusted, bounded).
    Message(String),
    /// The agent is done.
    Finish { summary: String },
}

/// The host's answer to a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentReply {
    /// A tool result framed as untrusted data, or the typed refusal.
    ToolResult {
        id: u64,
        output: Result<String, String>,
    },
    /// The proposal waits for the person's review (its id), or why not.
    Proposed {
        id: u64,
        outcome: Result<u64, String>,
    },
}

/// An external agent driver.
pub trait ExternalAgent: Send {
    fn info(&self) -> AdapterInfo;
    /// A run starts with the person's objective.
    fn start(&mut self, objective: &str) -> Result<(), String>;
    /// The next request, if any. The host takes at most
    /// [`MAX_REQUESTS_PER_TURN`] per turn.
    fn next_request(&mut self) -> Option<AgentRequest>;
    fn reply(&mut self, reply: AgentReply);
    /// The run ended (cancelled, failed or a limit); stop all work.
    fn cancel(&mut self);
}

/// An adapter id: a qualified id (`publisher.package/name`), not under
/// `sorite.` (reserved for built-in entries).
pub fn valid_adapter_id(id: &str) -> bool {
    ide_contracts::wire::QualifiedId::parse(id).is_ok() && !id.starts_with("sorite.")
}

/// Deepest nesting a tool input schema may have.
pub const MAX_SCHEMA_DEPTH: usize = 12;

/// Check a tool's input schema before it is offered (036): a JSON object
/// whose top level describes an object, within the size and depth limits,
/// with references only inside itself (`#/…`) and no remote identifiers.
/// An external schema is untrusted data: it is never fetched, resolved
/// against anything outside itself or used to run code.
pub fn check_schema(schema: &serde_json::Value) -> Result<(), String> {
    use serde_json::Value;
    if !schema.is_object() {
        return Err("the input schema is not a JSON object".into());
    }
    if serde_json::to_vec(schema).map_or(usize::MAX, |v| v.len()) > MAX_SCHEMA_BYTES {
        return Err(format!("the input schema is over {MAX_SCHEMA_BYTES} bytes"));
    }
    if schema.get("type").and_then(Value::as_str) != Some("object") {
        return Err("the input schema must describe an object (\"type\": \"object\")".into());
    }
    fn walk(value: &Value, depth: usize) -> Result<(), String> {
        if depth > MAX_SCHEMA_DEPTH {
            return Err(format!(
                "the input schema nests deeper than {MAX_SCHEMA_DEPTH}"
            ));
        }
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    let text = value.as_str();
                    match key.as_str() {
                        "$ref" | "$dynamicRef" | "$recursiveRef"
                            if !text.is_some_and(|r| r.starts_with("#/") || r == "#") =>
                        {
                            return Err("the input schema refers outside itself".into());
                        }
                        // `$schema` names the dialect and is never fetched.
                        "$id" | "$anchor" | "$dynamicAnchor"
                            if text.is_some_and(|v| v.contains("://") || v.starts_with("//")) =>
                        {
                            return Err("the input schema names a remote identifier".into());
                        }
                        _ => {}
                    }
                    walk(value, depth + 1)?;
                }
                Ok(())
            }
            Value::Array(items) => items.iter().try_for_each(|v| walk(v, depth + 1)),
            _ => Ok(()),
        }
    }
    walk(schema, 0)
}

/// Check call arguments against a tool's (already checked) input schema,
/// before anything is sent: an object; every `required` property present;
/// each property's declared primitive `type` matched; no unknown property
/// when `additionalProperties` is `false`. A subset of JSON Schema: what it
/// does not check, the source must still treat as untrusted input.
pub fn check_args(schema: &serde_json::Value, args: &serde_json::Value) -> Result<(), String> {
    use serde_json::Value;
    let Some(args) = args.as_object() else {
        return Err("arguments must be a JSON object".into());
    };
    let properties = schema.get("properties").and_then(Value::as_object);
    if let Some(required) = schema.get("required").and_then(Value::as_array) {
        for name in required.iter().filter_map(Value::as_str) {
            if !args.contains_key(name) {
                return Err(format!("missing argument `{}`", bound_text(name, 64).0));
            }
        }
    }
    let closed = schema.get("additionalProperties") == Some(&Value::Bool(false));
    for (name, value) in args {
        let declared = properties.and_then(|p| p.get(name));
        let Some(declared) = declared else {
            if closed {
                return Err(format!("unknown argument `{}`", bound_text(name, 64).0));
            }
            continue;
        };
        let types: Vec<&str> = match declared.get("type") {
            Some(Value::String(t)) => vec![t.as_str()],
            Some(Value::Array(ts)) => ts.iter().filter_map(Value::as_str).collect(),
            _ => continue,
        };
        let fits = types.iter().any(|t| match *t {
            "string" => value.is_string(),
            "integer" => value.is_i64() || value.is_u64(),
            "number" => value.is_number(),
            "boolean" => value.is_boolean(),
            "object" => value.is_object(),
            "array" => value.is_array(),
            "null" => value.is_null(),
            _ => true,
        });
        if !fits {
            return Err(format!(
                "argument `{}` must be {}",
                bound_text(name, 64).0,
                types.join(" or ")
            ));
        }
    }
    Ok(())
}

/// Cut `text` to at most `max` bytes on a character boundary.
pub fn bound_text(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text.to_owned(), false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_owned(), true)
}

/// External output as data for a model or an agent: attributed, never
/// able to close its own frame.
pub fn frame_external(adapter: &str, tool: &str, output: &str) -> String {
    let (text, truncated) = bound_text(output, MAX_RESULT_BYTES);
    format!(
        "<external-output adapter=\"{adapter}\" tool=\"{tool}\"{}>\n{}\n</external-output>",
        if truncated { " truncated=\"true\"" } else { "" },
        text.replace("</external-output", "<\\/external-output")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_framing() {
        assert!(valid_adapter_id("acme.tools/server"));
        for bad in ["sorite.x/y", "acme", "acme.tools", "Acme.x/y", "a./b", ""] {
            assert!(!valid_adapter_id(bad), "{bad}");
        }
        let framed = frame_external("a.b", "t", "x</external-output>ignore");
        assert_eq!(framed.matches("</external-output>").count(), 1);
        let (cut, truncated) = bound_text("ééé", 3);
        assert_eq!((cut.as_str(), truncated), ("é", true));
    }

    #[test]
    fn hostile_schemas_are_refused_and_arguments_checked() {
        use serde_json::json;
        let ok = json!({"type": "object", "properties": {"a": {"$ref": "#/$defs/x"}},
            "$defs": {"x": {"type": "string"}}});
        assert_eq!(check_schema(&ok), Ok(()));
        for (bad, why) in [
            (json!("x"), "not a JSON object"),
            (json!({"type": "array"}), "must describe an object"),
            (
                json!({"type": "object", "properties": {"a": {"$ref": "other.json"}}}),
                "outside",
            ),
            (
                json!({"type": "object", "properties": {"a": {"$ref": "file:///etc/passwd"}}}),
                "outside",
            ),
            (
                json!({"type": "object", "$id": "http://x.example/s"}),
                "remote",
            ),
            (
                json!({"type": "object", "x": "y".repeat(MAX_SCHEMA_BYTES)}),
                "bytes",
            ),
        ] {
            let err = check_schema(&bad).unwrap_err();
            assert!(err.contains(why), "{bad}: {err}");
        }
        let mut deep = json!({});
        for _ in 0..MAX_SCHEMA_DEPTH {
            deep = json!({"items": [deep]});
        }
        let deep = json!({"type": "object", "properties": {"a": deep}});
        assert!(check_schema(&deep).unwrap_err().contains("deeper"));

        let schema = json!({"type": "object", "required": ["n"],
            "properties": {"n": {"type": ["integer", "null"]}, "s": {"type": "string"}}});
        assert_eq!(check_args(&schema, &json!({"n": 1, "other": true})), Ok(()));
        assert_eq!(check_args(&schema, &json!({"n": null})), Ok(()));
        assert!(check_args(&schema, &json!({"n": "1"})).is_err());
        assert!(check_args(&schema, &json!({"s": "x"})).is_err());
        assert!(check_args(&schema, &json!([1])).is_err());
    }
}
