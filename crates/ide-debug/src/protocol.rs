//! Debug Adapter Protocol messages, validated on receipt.
//!
//! Every message is a JSON object with `seq` and `type`. Requests carry
//! `command` and optional `arguments`; responses carry `request_seq`,
//! `success`, `command`, optional `message` and `body`; events carry
//! `event` and optional `body` (<https://microsoft.github.io/debug-adapter-protocol/specification>).
//! Anything else is malformed, and a malformed message ends the session.

use serde_json::{Map, Value, json};

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Request {
        seq: i64,
        command: String,
        arguments: Value,
    },
    Response {
        seq: i64,
        request_seq: i64,
        success: bool,
        command: String,
        message: Option<String>,
        body: Value,
    },
    Event {
        seq: i64,
        event: String,
        body: Value,
    },
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MessageError {
    #[error("not JSON: {0}")]
    Json(String),
    #[error("not a protocol message: {0}")]
    Shape(&'static str),
}

fn field<'a>(
    object: &'a Map<String, Value>,
    name: &'static str,
) -> Result<&'a Value, MessageError> {
    object.get(name).ok_or(MessageError::Shape(name))
}

fn int(object: &Map<String, Value>, name: &'static str) -> Result<i64, MessageError> {
    field(object, name)?
        .as_i64()
        .ok_or(MessageError::Shape(name))
}

fn text(object: &Map<String, Value>, name: &'static str) -> Result<String, MessageError> {
    field(object, name)?
        .as_str()
        .map(str::to_owned)
        .ok_or(MessageError::Shape(name))
}

impl Message {
    /// Parse and validate one frame body.
    pub fn parse(bytes: &[u8]) -> Result<Self, MessageError> {
        let value: Value =
            serde_json::from_slice(bytes).map_err(|e| MessageError::Json(e.to_string()))?;
        let Value::Object(object) = value else {
            return Err(MessageError::Shape("object"));
        };
        let seq = int(&object, "seq")?;
        match field(&object, "type")?.as_str() {
            Some("request") => Ok(Message::Request {
                seq,
                command: text(&object, "command")?,
                arguments: object.get("arguments").cloned().unwrap_or(Value::Null),
            }),
            Some("response") => Ok(Message::Response {
                seq,
                request_seq: int(&object, "request_seq")?,
                success: field(&object, "success")?
                    .as_bool()
                    .ok_or(MessageError::Shape("success"))?,
                command: text(&object, "command")?,
                message: object
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                body: object.get("body").cloned().unwrap_or(Value::Null),
            }),
            Some("event") => Ok(Message::Event {
                seq,
                event: text(&object, "event")?,
                body: object.get("body").cloned().unwrap_or(Value::Null),
            }),
            _ => Err(MessageError::Shape("type")),
        }
    }

    /// The JSON body of a frame.
    pub fn to_bytes(&self) -> Vec<u8> {
        let value = match self {
            Message::Request {
                seq,
                command,
                arguments,
            } => {
                let mut v = json!({ "seq": seq, "type": "request", "command": command });
                if !arguments.is_null() {
                    v["arguments"] = arguments.clone();
                }
                v
            }
            Message::Response {
                seq,
                request_seq,
                success,
                command,
                message,
                body,
            } => {
                let mut v = json!({
                    "seq": seq, "type": "response", "request_seq": request_seq,
                    "success": success, "command": command,
                });
                if let Some(message) = message {
                    v["message"] = Value::from(message.as_str());
                }
                if !body.is_null() {
                    v["body"] = body.clone();
                }
                v
            }
            Message::Event { seq, event, body } => {
                let mut v = json!({ "seq": seq, "type": "event", "event": event });
                if !body.is_null() {
                    v["body"] = body.clone();
                }
                v
            }
        };
        serde_json::to_vec(&value).expect("JSON values always serialize")
    }
}

/// `Content-Length` framing of one message.
pub fn frame(message: &Message) -> Vec<u8> {
    let body = message.to_bytes();
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(&body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip_and_bad_shapes_are_refused() {
        let event = Message::Event {
            seq: 3,
            event: "stopped".into(),
            body: json!({ "reason": "breakpoint", "threadId": 1 }),
        };
        assert_eq!(Message::parse(&event.to_bytes()).unwrap(), event);
        let response = Message::Response {
            seq: 4,
            request_seq: 1,
            success: false,
            command: "launch".into(),
            message: Some("no program".into()),
            body: Value::Null,
        };
        assert_eq!(Message::parse(&response.to_bytes()).unwrap(), response);
        for (bad, why) in [
            (&b"[1]"[..], "object"),
            (br#"{"type":"event","event":"x"}"#, "seq"),
            (br#"{"seq":1,"type":"reply"}"#, "type"),
            (
                br#"{"seq":1,"type":"response","request_seq":1,"command":"x"}"#,
                "success",
            ),
            (br#"{"seq":"1","type":"event","event":"x"}"#, "seq"),
        ] {
            assert_eq!(Message::parse(bad), Err(MessageError::Shape(why)), "{why}");
        }
        assert!(matches!(Message::parse(b"{"), Err(MessageError::Json(_))));
        let framed = frame(&event);
        assert!(framed.starts_with(b"Content-Length: "));
    }
}
