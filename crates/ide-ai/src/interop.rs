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
/// Longest progress message or finish summary kept from an external agent
/// (longer ones are cut).
pub const MAX_MESSAGE_BYTES: usize = 4 * 1024;
/// Longest tool name accepted in an agent's tool call.
pub const MAX_TOOL_NAME_BYTES: usize = 256;
/// Largest proposal (as JSON) taken from an external agent.
pub const MAX_PROPOSAL_BYTES: usize = 4 * 1024 * 1024;
/// Requests from one agent waiting for the owner, in bytes. One request
/// larger than this (a proposal up to [`MAX_PROPOSAL_BYTES`]) may wait
/// alone.
pub const MAX_QUEUED_BYTES: usize = 4 * 1024 * 1024;
/// Calls one tool source may have open (started, not answered or
/// cancelled) at once.
pub const MAX_OPEN_CALLS: usize = 16;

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
    /// Stop a tool call this agent asked for (its request id); a result
    /// that arrives after is dropped.
    Cancel { id: u64 },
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
    /// The tools this run may call now, as the host lists them: sent when
    /// the run starts and again when the list changes. Listing grants
    /// nothing; every call is checked when it is made.
    fn offer_tools(&mut self, tools: Vec<ExternalTool>) {
        let _ = tools;
    }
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

/// Keywords that only describe; they are kept and never checked.
const ANNOTATIONS: &[&str] = &[
    "$schema",
    "$id",
    "$comment",
    "title",
    "description",
    "default",
    "examples",
    "deprecated",
    "readOnly",
    "writeOnly",
    // An annotation unless a format-assertion vocabulary is in use (JSON
    // Schema 2020-12, 7.2); Sorite never asserts it.
    "format",
];

/// Keywords [`check_args`] enforces.
const CHECKED: &[&str] = &[
    "type",
    "enum",
    "const",
    "properties",
    "required",
    "additionalProperties",
    "items",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "minLength",
    "maxLength",
    "minItems",
    "maxItems",
];

/// Check an external tool's input schema before it is offered: a JSON
/// object describing an object, at most [`MAX_SCHEMA_BYTES`] and
/// [`MAX_SCHEMA_DEPTH`] deep, using only the supported subset of JSON
/// Schema. Every keyword is either an annotation ([`ANNOTATIONS`]) or one
/// that [`check_args`] enforces ([`CHECKED`]); a schema using any other
/// keyword (`pattern`, `oneOf`, `$ref`, `patternProperties`, ...) is
/// refused rather than accepted with a constraint nobody checks.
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
    fn subschema(value: &Value, depth: usize) -> Result<(), String> {
        if depth > MAX_SCHEMA_DEPTH {
            return Err(format!(
                "the input schema nests deeper than {MAX_SCHEMA_DEPTH}"
            ));
        }
        let Value::Object(map) = value else {
            return Err("a schema inside the input schema is not an object".into());
        };
        for (key, value) in map {
            let key = key.as_str();
            if ANNOTATIONS.contains(&key) {
                if key == "$id"
                    && value
                        .as_str()
                        .is_some_and(|v| v.contains("://") || v.starts_with("//"))
                {
                    return Err("the input schema names a remote identifier".into());
                }
                continue;
            }
            if !CHECKED.contains(&key) {
                return Err(format!(
                    "the input schema uses `{}`, which Sorite does not check",
                    bound_text(key, 64).0
                ));
            }
            match key {
                "type" => {
                    let names: Vec<&Value> = match value {
                        Value::Array(names) => names.iter().collect(),
                        other => vec![other],
                    };
                    for name in names {
                        if !matches!(
                            name.as_str(),
                            Some(
                                "string"
                                    | "integer"
                                    | "number"
                                    | "boolean"
                                    | "object"
                                    | "array"
                                    | "null"
                            )
                        ) {
                            return Err("the input schema has an unknown `type`".into());
                        }
                    }
                }
                "enum" if !value.is_array() => {
                    return Err("`enum` must be an array".into());
                }
                "properties" => {
                    let Value::Object(properties) = value else {
                        return Err("`properties` must be an object".into());
                    };
                    for property in properties.values() {
                        subschema(property, depth + 1)?;
                    }
                }
                "required"
                    if !value
                        .as_array()
                        .is_some_and(|r| r.iter().all(Value::is_string)) =>
                {
                    return Err("`required` must be a list of names".into());
                }
                "additionalProperties" if !value.is_boolean() => {
                    return Err(
                        "`additionalProperties` must be true or false (a schema there is not checked)"
                            .into(),
                    );
                }
                "items" => subschema(value, depth + 1)?,
                "minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum"
                    if !value.is_number() =>
                {
                    return Err(format!("`{key}` must be a number"));
                }
                "minLength" | "maxLength" | "minItems" | "maxItems" if !value.is_u64() => {
                    return Err(format!("`{key}` must be a whole number"));
                }
                _ => {}
            }
        }
        Ok(())
    }
    subschema(schema, 0)
}

/// Check call arguments against a tool's input schema (already accepted by
/// [`check_schema`]) before anything is sent, enforcing every constraint
/// keyword it allows: `type`, `enum`, `const`, `properties`, `required`,
/// `additionalProperties: false`, `items`, numeric bounds, string length
/// (in characters) and array length, at every depth. The source must still
/// treat its input as untrusted.
pub fn check_args(schema: &serde_json::Value, args: &serde_json::Value) -> Result<(), String> {
    if !args.is_object() {
        return Err("arguments must be a JSON object".into());
    }
    check_value(schema, args, "arguments")
}

fn check_value(
    schema: &serde_json::Value,
    value: &serde_json::Value,
    at: &str,
) -> Result<(), String> {
    use serde_json::Value;
    let types: Vec<&str> = match schema.get("type") {
        Some(Value::String(t)) => vec![t.as_str()],
        Some(Value::Array(ts)) => ts.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    if !types.is_empty()
        && !types.iter().any(|t| match *t {
            "string" => value.is_string(),
            "integer" => {
                value.is_i64() || value.is_u64() || value.as_f64().is_some_and(|f| f.fract() == 0.0)
            }
            "number" => value.is_number(),
            "boolean" => value.is_boolean(),
            "object" => value.is_object(),
            "array" => value.is_array(),
            "null" => value.is_null(),
            _ => false,
        })
    {
        return Err(format!("{at} must be {}", types.join(" or ")));
    }
    if let Some(allowed) = schema.get("enum").and_then(Value::as_array)
        && !allowed.contains(value)
    {
        return Err(format!("{at} is not one of the allowed values"));
    }
    if let Some(expected) = schema.get("const")
        && expected != value
    {
        return Err(format!("{at} is not the required value"));
    }
    if let Some(n) = value.as_f64() {
        let bound = |key: &str| schema.get(key).and_then(Value::as_f64);
        let out = bound("minimum").is_some_and(|m| n < m)
            || bound("maximum").is_some_and(|m| n > m)
            || bound("exclusiveMinimum").is_some_and(|m| n <= m)
            || bound("exclusiveMaximum").is_some_and(|m| n >= m);
        if out {
            return Err(format!("{at} is out of range"));
        }
    }
    let count = |key: &str| schema.get(key).and_then(Value::as_u64);
    let within = |len: usize, min: &str, max: &str| {
        let len = len as u64;
        count(min).is_none_or(|m| len >= m) && count(max).is_none_or(|m| len <= m)
    };
    if let Some(text) = value.as_str()
        && !within(text.chars().count(), "minLength", "maxLength")
    {
        return Err(format!("{at} has the wrong length"));
    }
    if let Some(items) = value.as_array() {
        if !within(items.len(), "minItems", "maxItems") {
            return Err(format!("{at} has the wrong number of items"));
        }
        if let Some(item) = schema.get("items") {
            for (n, value) in items.iter().enumerate() {
                check_value(item, value, &format!("{at}[{n}]"))?;
            }
        }
    }
    if let Some(object) = value.as_object() {
        let properties = schema.get("properties").and_then(Value::as_object);
        if let Some(required) = schema.get("required").and_then(Value::as_array) {
            for name in required.iter().filter_map(Value::as_str) {
                if !object.contains_key(name) {
                    return Err(format!("missing argument `{}`", bound_text(name, 64).0));
                }
            }
        }
        let closed = schema.get("additionalProperties") == Some(&Value::Bool(false));
        for (name, value) in object {
            match properties.and_then(|p| p.get(name)) {
                Some(declared) => check_value(
                    declared,
                    value,
                    &format!("argument `{}`", bound_text(name, 64).0),
                )?,
                None if closed => {
                    return Err(format!("unknown argument `{}`", bound_text(name, 64).0));
                }
                None => {}
            }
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
        let ok = json!({"type": "object", "$schema": "https://json-schema.org/draft/2020-12/schema",
            "description": "d", "properties": {"a": {"type": "string", "format": "uri"}}});
        assert_eq!(check_schema(&ok), Ok(()));
        for (bad, why) in [
            (json!("x"), "not a JSON object"),
            (json!({"type": "array"}), "must describe an object"),
            (
                json!({"type": "object", "properties": {"a": {"$ref": "other.json"}}}),
                "`$ref`",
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
            deep = json!({"items": deep});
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

    /// 036 review: a constraint that would not be checked is refused, so
    /// accepting a schema never implies validation that does not happen.
    #[test]
    fn constraints_sorite_does_not_check_are_refused() {
        use serde_json::json;
        for keyword in [
            json!({"pattern": "^a"}),
            json!({"oneOf": [{"type": "string"}]}),
            json!({"anyOf": [{"type": "string"}]}),
            json!({"allOf": [{"type": "string"}]}),
            json!({"not": {"type": "string"}}),
            json!({"if": {}, "then": {}}),
            json!({"$ref": "#/$defs/x"}),
            json!({"multipleOf": 2}),
            json!({"uniqueItems": true}),
            json!({"patternProperties": {"a": {}}}),
            json!({"propertyNames": {"maxLength": 3}}),
            json!({"prefixItems": [{}]}),
            json!({"contains": {}}),
            json!({"minProperties": 1}),
            json!({"dependentRequired": {"a": ["b"]}}),
            json!({"unevaluatedProperties": false}),
            json!({"additionalProperties": {"type": "string"}}),
            json!({"x-vendor": 1}),
        ] {
            let schema = json!({"type": "object", "properties": {"a": keyword}});
            let err = check_schema(&schema).unwrap_err();
            assert!(
                err.contains("not check") || err.contains("true or false"),
                "{schema}: {err}"
            );
            // At the top level too.
            let mut top = keyword.clone();
            top["type"] = json!("object");
            assert!(check_schema(&top).is_err(), "{top}");
        }
    }

    #[test]
    fn every_supported_constraint_is_enforced_at_every_depth() {
        use serde_json::json;
        let schema = json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["mode", "files"],
            "properties": {
                "mode": {"enum": ["fast", "full"]},
                "version": {"const": 2},
                "count": {"type": "integer", "minimum": 1, "maximum": 10},
                "ratio": {"type": "number", "exclusiveMinimum": 0, "exclusiveMaximum": 1},
                "name": {"type": "string", "minLength": 2, "maxLength": 4},
                "files": {
                    "type": "array", "minItems": 1, "maxItems": 2,
                    "items": {
                        "type": "object", "required": ["path"], "additionalProperties": false,
                        "properties": {"path": {"type": "string"}}
                    }
                }
            }
        });
        assert_eq!(check_schema(&schema), Ok(()));
        let good = json!({"mode": "fast", "version": 2, "count": 3, "ratio": 0.5,
            "name": "ééé", "files": [{"path": "a"}]});
        assert_eq!(check_args(&schema, &good), Ok(()));
        let with = |key: &str, value: serde_json::Value| {
            let mut args = good.clone();
            args[key] = value;
            check_args(&schema, &args)
        };
        assert!(with("mode", json!("slow")).is_err(), "enum");
        assert!(with("version", json!(3)).is_err(), "const");
        assert!(with("count", json!(0)).is_err(), "minimum");
        assert!(with("count", json!(11)).is_err(), "maximum");
        assert!(with("count", json!(2.5)).is_err(), "integer");
        assert!(with("ratio", json!(1)).is_err(), "exclusiveMaximum");
        assert!(with("ratio", json!(0)).is_err(), "exclusiveMinimum");
        assert!(with("name", json!("a")).is_err(), "minLength");
        assert!(with("name", json!("abcde")).is_err(), "maxLength");
        assert!(with("files", json!([])).is_err(), "minItems");
        assert!(
            with(
                "files",
                json!([{"path": "a"}, {"path": "b"}, {"path": "c"}])
            )
            .is_err(),
            "maxItems"
        );
        assert!(with("files", json!([{"path": 1}])).is_err(), "nested type");
        assert!(with("files", json!([{}])).is_err(), "nested required");
        assert!(
            with("files", json!([{"path": "a", "x": 1}])).is_err(),
            "nested closed"
        );
        assert!(with("extra", json!(1)).is_err(), "closed");
    }
}
