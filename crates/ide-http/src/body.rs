//! How a response body is shown: formatted JSON, text, or a note for
//! binary content. Never rendered as HTML; HTML bodies are shown as text.

use crate::send::ResponseData;

/// Largest body formatted as JSON, in bytes.
pub const MAX_FORMATTED_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyKind {
    Empty,
    Json,
    Text,
    Binary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyView {
    pub kind: BodyKind,
    /// What to show: formatted JSON, the text, or a one-line note.
    pub text: String,
    /// The content type as sent.
    pub content_type: Option<String>,
}

fn is_textual(content_type: &str) -> bool {
    let t = content_type.to_ascii_lowercase();
    t.starts_with("text/")
        || [
            "json",
            "xml",
            "javascript",
            "yaml",
            "x-www-form-urlencoded",
            "graphql",
            "csv",
        ]
        .iter()
        .any(|k| t.contains(k))
}

/// The view of `response`'s body.
pub fn view(response: &ResponseData) -> BodyView {
    let content_type = response.header("content-type").map(str::to_owned);
    let body = &response.body;
    if body.is_empty() {
        return BodyView {
            kind: BodyKind::Empty,
            text: String::new(),
            content_type,
        };
    }
    let declared_json = content_type
        .as_deref()
        .is_some_and(|t| t.to_ascii_lowercase().contains("json"));
    if declared_json
        && body.len() <= MAX_FORMATTED_BYTES
        && !response.truncated
        && let Ok(value) = serde_json::from_slice::<serde_json::Value>(body)
        && let Ok(text) = serde_json::to_string_pretty(&value)
    {
        return BodyView {
            kind: BodyKind::Json,
            text,
            content_type,
        };
    }
    let textual = content_type.as_deref().is_some_and(is_textual)
        || (content_type.is_none() && !body.contains(&0));
    match std::str::from_utf8(body) {
        Ok(text) if textual || !text.contains('\0') => BodyView {
            kind: BodyKind::Text,
            text: text.to_owned(),
            content_type,
        },
        // A body cut inside a character is still text.
        Err(e) if textual && response.truncated && e.error_len().is_none() => BodyView {
            kind: BodyKind::Text,
            text: String::from_utf8_lossy(&body[..e.valid_up_to()]).into_owned(),
            content_type,
        },
        _ => BodyView {
            kind: BodyKind::Binary,
            text: format!(
                "{} bytes of {}",
                body.len(),
                content_type.as_deref().unwrap_or("binary data")
            ),
            content_type,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn response(content_type: Option<&str>, body: &[u8]) -> ResponseData {
        ResponseData {
            status: 200,
            headers: content_type
                .map(|t| vec![("content-type".to_owned(), t.to_owned())])
                .unwrap_or_default(),
            body: body.to_vec(),
            truncated: false,
            headers_after: Duration::ZERO,
            redirects: vec![],
            not_followed: None,
        }
    }

    #[test]
    fn json_text_html_and_binary() {
        let v = view(&response(Some("application/json"), br#"{"a":[1,2]}"#));
        assert_eq!(v.kind, BodyKind::Json);
        assert!(v.text.contains("\n  \"a\": ["));
        let v = view(&response(Some("application/json"), b"{not json"));
        assert_eq!(v.kind, BodyKind::Text);
        let v = view(&response(Some("text/html"), b"<script>alert(1)</script>"));
        assert_eq!(
            v.kind,
            BodyKind::Text,
            "HTML is shown as text, never rendered"
        );
        let v = view(&response(Some("image/png"), &[0x89, b'P', 0, 1, 0xff]));
        assert_eq!(v.kind, BodyKind::Binary);
        assert!(v.text.contains("5 bytes of image/png"));
        assert_eq!(view(&response(None, b"")).kind, BodyKind::Empty);
    }
}
