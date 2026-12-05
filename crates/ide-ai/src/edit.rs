//! Structured edit proposals from a model, parsed strictly.
//!
//! A model never edits files. For an edit request it must answer with one
//! JSON object in the format described by [`EDIT_FORMAT`]. [`parse_edit_plan`]
//! accepts exactly that (optionally inside one fenced block) and nothing
//! else: unknown fields, free text around the object, absolute or escaping
//! paths and oversized plans are refused. The host then turns the plan into
//! a reviewable proposal, checking every path and revision against what was
//! actually shared; nothing is applied without the user's review.

use std::path::{Component, Path};

use serde::Deserialize;

/// Most files one plan may touch (changed plus new).
pub const MAX_PLAN_FILES: usize = 20;
/// Most edits in one plan, over all files.
pub const MAX_PLAN_EDITS: usize = 200;
/// Largest plan accepted, in bytes of JSON.
pub const MAX_PLAN_BYTES: usize = 512 * 1024;
/// Longest explanation, evidence line or conflict note kept.
const MAX_NOTE_CHARS: usize = 4_000;

/// The instruction appended to edit requests. It describes the only answer
/// format the editor accepts.
pub const EDIT_FORMAT: &str = "Answer with exactly one JSON object and nothing else, in this format:\n\
{\"explanation\": string, \"evidence\": [string], \"conflicts\": [string],\n \
\"changes\": [{\"path\": string, \"revision\": string, \"edits\": [{\"start_line\": number, \"end_line\": number, \"old_text\": string, \"new_text\": string}]}],\n \
\"new_files\": [{\"path\": string, \"text\": string}]}\n\
Rules: `path` is the workspace-relative path shown as `name` in a <context> element, and \
`revision` is that element's `revision` attribute, copied exactly. Only change files that were \
shared with you. Lines are 1-based and inclusive; `old_text` is the exact current text of lines \
start_line..=end_line including their final newline. To insert before line N without replacing \
anything, use start_line N, end_line N-1 and an empty old_text. `new_files` are files that do not \
exist yet. Put anything you could not do, or any doubt, in `conflicts`. Do not invent paths.";

/// A model's proposed edit, before the host validates it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditPlan {
    pub explanation: String,
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub conflicts: Vec<String>,
    #[serde(default)]
    pub changes: Vec<PlannedFile>,
    #[serde(default)]
    pub new_files: Vec<PlannedNewFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedFile {
    pub path: String,
    /// The revision the model saw, as shown in the context.
    pub revision: String,
    pub edits: Vec<LineEdit>,
}

/// Replace lines `start_line..=end_line` (1-based), which must currently
/// read `old_text`. `end_line == start_line - 1` inserts before
/// `start_line`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineEdit {
    pub start_line: u32,
    pub end_line: u32,
    pub old_text: String,
    pub new_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedNewFile {
    pub path: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditPlanError {
    #[error("the answer is not a single JSON edit proposal: {0}")]
    NotJson(String),
    #[error("the proposal is too large: {0}")]
    TooLarge(String),
    #[error("the proposal has an unsafe path `{0}`: {1}")]
    UnsafePath(String, &'static str),
    #[error("the proposal is invalid: {0}")]
    Invalid(String),
}

/// Parse a model's answer as an [`EditPlan`]. The answer must be the JSON
/// object alone, or the object alone inside one fenced code block.
pub fn parse_edit_plan(answer: &str) -> Result<EditPlan, EditPlanError> {
    if answer.len() > MAX_PLAN_BYTES {
        return Err(EditPlanError::TooLarge(format!(
            "{} bytes (limit {MAX_PLAN_BYTES})",
            answer.len()
        )));
    }
    let json = unfence(answer.trim())
        .ok_or_else(|| EditPlanError::NotJson("text outside the JSON object".into()))?;
    if !json.starts_with('{') || !json.ends_with('}') {
        return Err(EditPlanError::NotJson(
            "the answer must be one JSON object and nothing else".into(),
        ));
    }
    let mut plan: EditPlan =
        serde_json::from_str(json).map_err(|e| EditPlanError::NotJson(e.to_string()))?;
    let files = plan.changes.len() + plan.new_files.len();
    if files == 0 {
        return Err(EditPlanError::Invalid("it changes nothing".into()));
    }
    if files > MAX_PLAN_FILES {
        return Err(EditPlanError::TooLarge(format!(
            "{files} files (limit {MAX_PLAN_FILES})"
        )));
    }
    let edits: usize = plan.changes.iter().map(|c| c.edits.len()).sum();
    if edits > MAX_PLAN_EDITS {
        return Err(EditPlanError::TooLarge(format!(
            "{edits} edits (limit {MAX_PLAN_EDITS})"
        )));
    }
    let mut seen = Vec::new();
    for path in plan
        .changes
        .iter()
        .map(|c| &c.path)
        .chain(plan.new_files.iter().map(|n| &n.path))
    {
        check_relative(path)?;
        if seen.contains(&path) {
            return Err(EditPlanError::Invalid(format!("`{path}` appears twice")));
        }
        seen.push(path);
    }
    for change in &plan.changes {
        if change.edits.is_empty() {
            return Err(EditPlanError::Invalid(format!(
                "`{}` is listed without edits",
                change.path
            )));
        }
        for edit in &change.edits {
            if edit.start_line == 0 || edit.end_line + 1 < edit.start_line {
                return Err(EditPlanError::Invalid(format!(
                    "`{}` has an invalid line range {}..={}",
                    change.path, edit.start_line, edit.end_line
                )));
            }
            if edit.end_line + 1 == edit.start_line && !edit.old_text.is_empty() {
                return Err(EditPlanError::Invalid(format!(
                    "`{}`: an insertion must have an empty old_text",
                    change.path
                )));
            }
        }
    }
    plan.explanation = bounded(&plan.explanation);
    plan.evidence = plan.evidence.iter().take(20).map(|e| bounded(e)).collect();
    plan.conflicts = plan.conflicts.iter().take(20).map(|e| bounded(e)).collect();
    Ok(plan)
}

/// The body of a single fenced block, or the text itself if it has no
/// fence. `None` if there is text outside the fence.
fn unfence(text: &str) -> Option<&str> {
    let Some(rest) = text.strip_prefix("```") else {
        return Some(text);
    };
    let newline = rest.find('\n')?;
    let tag = rest[..newline].trim();
    if !(tag.is_empty() || tag == "json") {
        return None;
    }
    let body = rest[newline + 1..].strip_suffix("```")?;
    if body.contains("```") {
        return None;
    }
    Some(body.trim())
}

/// A path the model may name: relative, normal components only, `/`
/// separators, no drive or root.
pub fn check_relative(path: &str) -> Result<(), EditPlanError> {
    let unsafe_path = |why| Err(EditPlanError::UnsafePath(path.to_owned(), why));
    if path.is_empty() || path.len() > 1024 {
        return unsafe_path("empty or too long");
    }
    if path.chars().any(char::is_control) {
        return unsafe_path("control characters are not accepted");
    }
    if path.contains('\\') || path.contains(':') {
        return unsafe_path("use `/` separators and no drive or stream names");
    }
    let parsed = Path::new(path);
    if parsed.is_absolute() || path.starts_with('/') {
        return unsafe_path("absolute paths are not accepted");
    }
    for component in parsed.components() {
        match component {
            Component::Normal(_) => {}
            Component::ParentDir => return unsafe_path("`..` is not accepted"),
            _ => return unsafe_path("only plain path components are accepted"),
        }
    }
    Ok(())
}

fn bounded(text: &str) -> String {
    if text.chars().count() <= MAX_NOTE_CHARS {
        text.to_owned()
    } else {
        let mut cut: String = text.chars().take(MAX_NOTE_CHARS).collect();
        cut.push('…');
        cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r##"{"explanation":"rename","evidence":["e"],"conflicts":[],
        "changes":[{"path":"src/a.rs","revision":"3","edits":[
            {"start_line":2,"end_line":2,"old_text":"let x = 1;\n","new_text":"let y = 1;\n"}]}],
        "new_files":[{"path":"tests/a.rs","text":"#[test] fn t() {}\n"}]}"##;

    #[test]
    fn accepts_the_object_alone_or_in_one_fence() {
        let plan = parse_edit_plan(GOOD).unwrap();
        assert_eq!(plan.changes[0].path, "src/a.rs");
        assert_eq!(plan.new_files.len(), 1);
        let fenced = format!("```json\n{GOOD}\n```");
        assert_eq!(parse_edit_plan(&fenced).unwrap(), plan);
    }

    #[test]
    fn refuses_free_text_unknown_fields_and_unsafe_paths() {
        assert!(matches!(
            parse_edit_plan(&format!("Sure! {GOOD}")),
            Err(EditPlanError::NotJson(_))
        ));
        assert!(matches!(
            parse_edit_plan(&format!("```json\n{GOOD}\n```\nDone.")),
            Err(EditPlanError::NotJson(_))
        ));
        let extra = GOOD.replacen("\"explanation\"", "\"run\":\"rm -rf /\",\"explanation\"", 1);
        assert!(matches!(
            parse_edit_plan(&extra),
            Err(EditPlanError::NotJson(_))
        ));
        for bad in [
            "/etc/passwd",
            "../x.rs",
            "src/../../x",
            "C:/x",
            "a\\\\b",
            "a\\u0000b",
            "",
        ] {
            let plan = GOOD.replace("src/a.rs", bad);
            assert!(
                matches!(parse_edit_plan(&plan), Err(EditPlanError::UnsafePath(..))),
                "{bad}"
            );
        }
    }

    #[test]
    fn refuses_empty_duplicate_and_invalid_ranges() {
        assert!(parse_edit_plan(r#"{"explanation":"x"}"#).is_err());
        let dup = GOOD.replace("tests/a.rs", "src/a.rs");
        assert!(matches!(
            parse_edit_plan(&dup),
            Err(EditPlanError::Invalid(_))
        ));
        let zero = GOOD.replace("\"start_line\":2", "\"start_line\":0");
        assert!(matches!(
            parse_edit_plan(&zero),
            Err(EditPlanError::Invalid(_))
        ));
        let backwards = GOOD.replace("\"end_line\":2", "\"end_line\":0");
        assert!(matches!(
            parse_edit_plan(&backwards),
            Err(EditPlanError::Invalid(_))
        ));
        let big = "x".repeat(MAX_PLAN_BYTES + 1);
        assert!(matches!(
            parse_edit_plan(&big),
            Err(EditPlanError::TooLarge(_))
        ));
    }
}
