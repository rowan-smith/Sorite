//! Inline (ghost text) suggestions: the request key, the answer cleanup
//! and the size bounds.
//!
//! A suggestion is only ever shown for the exact state it was asked for:
//! the same document, revision, caret, selection, model configuration and
//! permission epoch ([`GhostKey`]). Anything else is stale and dropped.

/// Marks the caret in the shared window of code.
pub const CURSOR_MARKER: &str = "<|cursor|>";

/// The instruction for inline suggestions.
pub const INLINE_SYSTEM: &str = "You complete code inside an editor. The shared code contains the \
marker <|cursor|> where the caret is. Answer with only the text to insert at the marker: no \
explanation, no repetition of the code before the marker, no markdown. Answer with nothing if \
no completion is useful.";

/// Bounds for one suggestion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InlineLimits {
    pub max_lines: usize,
    pub max_bytes: usize,
}

impl Default for InlineLimits {
    fn default() -> Self {
        Self {
            max_lines: 12,
            max_bytes: 4 * 1024,
        }
    }
}

/// Everything a suggestion depends on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GhostKey {
    pub document: u64,
    pub revision: u64,
    pub caret: usize,
    pub selection: (usize, usize),
    /// The AI configuration generation (provider, model, routes).
    pub generation: u64,
    /// The workspace permission epoch.
    pub epoch: u64,
}

/// The text to show from a model's answer, bounded. Removes one wrapping
/// code fence and an echoed cursor marker; `None` if nothing is left.
pub fn clean_suggestion(answer: &str, limits: InlineLimits) -> Option<String> {
    let mut text = answer.replace(CURSOR_MARKER, "");
    if let Some(rest) = text.trim().strip_prefix("```") {
        // Fenced answer: keep the body only.
        let body = rest.split_once('\n').map_or("", |(_, b)| b);
        text = body
            .rsplit_once("```")
            .map_or(body, |(b, _)| b)
            .trim_end_matches('\n')
            .to_owned();
    }
    let mut out = String::new();
    for (index, line) in text.split('\n').enumerate() {
        if index >= limits.max_lines {
            break;
        }
        let addition = if index == 0 {
            line.len()
        } else {
            line.len() + 1
        };
        if out.len() + addition > limits.max_bytes {
            break;
        }
        if index > 0 {
            out.push('\n');
        }
        out.push_str(line);
    }
    let out = out.trim_end().to_owned();
    (!out.trim().is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions_are_cleaned_and_bounded() {
        let limits = InlineLimits {
            max_lines: 2,
            max_bytes: 20,
        };
        assert_eq!(clean_suggestion("x + 1", limits).as_deref(), Some("x + 1"));
        assert_eq!(
            clean_suggestion("```rust\nlet a = 1;\n```", limits).as_deref(),
            Some("let a = 1;")
        );
        assert_eq!(
            clean_suggestion("a\nb\nc\nd", limits).as_deref(),
            Some("a\nb")
        );
        assert_eq!(
            clean_suggestion(&"y".repeat(40), limits),
            None,
            "a first line over the byte bound is dropped, not cut mid-token"
        );
        assert_eq!(clean_suggestion("  \n ", limits), None);
        assert_eq!(
            clean_suggestion("<|cursor|>done", limits).as_deref(),
            Some("done")
        );
    }
}
