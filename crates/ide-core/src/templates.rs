//! Live and surround templates.
//!
//! A template is snippet text (the LSP snippet syntax: `$1`, `${1:name}`,
//! `$0`, variables) with a prefix. Typing the prefix and pressing Tab
//! replaces it with the template (a *live* template); a template that uses
//! `$TM_SELECTED_TEXT` (or `$SELECTION`) can also wrap the selection
//! (a *surround* template). Users add templates in `settings.toml`:
//!
//! ```toml
//! [[template]]
//! prefix = "todo"
//! body = "// TODO(${1:who}): $0"
//! description = "A to-do comment"
//! languages = ["rust", "typescript"]   # empty or absent: every language
//! ```
//!
//! A few language-neutral surround templates (brackets and quotes) are
//! built in. Expansion is one undo step and starts a tab-stop session like
//! a snippet completion.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use super::Ide;
use super::transaction::{ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange};
use crate::documents::DocumentId;
use ide_languages::lsp::semantic::expand_snippet_fields;

/// Templates kept from `settings.toml` (the rest are ignored).
pub const MAX_TEMPLATES: usize = 256;
/// Longest prefix and body kept, in chars.
pub const MAX_PREFIX: usize = 64;
pub const MAX_BODY: usize = 4096;
/// Longest selection a surround template wraps, in chars.
pub const MAX_SURROUNDED: usize = 1 << 20;

/// One user template (`[[template]]`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Template {
    pub prefix: String,
    pub body: String,
    pub description: String,
    /// Language ids it applies to; empty: every language.
    pub languages: Vec<String>,
}

/// A template offered for a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateInfo {
    /// Its index in [`Ide::templates_for`]'s list (stable until settings change).
    pub index: usize,
    pub prefix: String,
    pub description: String,
    /// Uses the selected text, so it can wrap a selection.
    pub surround: bool,
}

const BUILT_IN: &[(&str, &str, &str)] = &[
    ("(", "($TM_SELECTED_TEXT)$0", "Surround with parentheses"),
    ("[", "[$TM_SELECTED_TEXT]$0", "Surround with brackets"),
    ("{", "{$TM_SELECTED_TEXT}$0", "Surround with braces"),
    (
        "\"",
        "\"$TM_SELECTED_TEXT\"$0",
        "Surround with double quotes",
    ),
    ("'", "'$TM_SELECTED_TEXT'$0", "Surround with single quotes"),
];

fn is_surround(body: &str) -> bool {
    [
        "$TM_SELECTED_TEXT",
        "${TM_SELECTED_TEXT",
        "$SELECTION",
        "${SELECTION",
    ]
    .iter()
    .any(|v| body.contains(v))
}

impl Ide {
    /// The templates that apply to a document's language: the user's
    /// first (bounded), then the built-in surround templates.
    fn template_bodies(&self, id: DocumentId) -> Vec<(String, String, String)> {
        let Some(doc) = self.documents.get(&id) else {
            return Vec::new();
        };
        let language = doc.language.as_str();
        let mut out: Vec<(String, String, String)> = self
            .settings
            .template
            .iter()
            .take(MAX_TEMPLATES)
            .filter(|t| {
                !t.prefix.trim().is_empty()
                    && !t.body.is_empty()
                    && t.prefix.chars().count() <= MAX_PREFIX
                    && t.body.chars().count() <= MAX_BODY
                    && (t.languages.is_empty() || t.languages.iter().any(|l| l == language))
            })
            .map(|t| (t.prefix.clone(), t.body.clone(), t.description.clone()))
            .collect();
        out.extend(
            BUILT_IN
                .iter()
                .map(|(p, b, d)| ((*p).to_owned(), (*b).to_owned(), (*d).to_owned())),
        );
        out
    }

    pub fn templates_for(&self, id: DocumentId) -> Vec<TemplateInfo> {
        self.template_bodies(id)
            .into_iter()
            .enumerate()
            .map(|(index, (prefix, body, description))| TemplateInfo {
                index,
                surround: is_surround(&body),
                prefix,
                description,
            })
            .collect()
    }

    /// Replace `range` (chars) with template `index`. For a live template
    /// `range` is the typed prefix; for a surround template it is the
    /// selection, which the template wraps. Continuation lines get the
    /// first line's indentation and tabs follow the language's
    /// indentation settings. One undo step; the first tab stop is selected.
    pub fn expand_template(
        &mut self,
        id: DocumentId,
        index: usize,
        range: Range<usize>,
    ) -> Result<(), String> {
        let (_, body, _) = self
            .template_bodies(id)
            .into_iter()
            .nth(index)
            .ok_or("no such template")?;
        let formatting = self.formatting_of(id)?;
        let doc = self.documents.get(&id).ok_or("no document")?;
        let len = doc.text.len_chars();
        if range.start > range.end || range.end > len {
            return Err("the range is outside the document".into());
        }
        if range.len() > MAX_SURROUNDED {
            return Err("the selection is too large to surround".into());
        }
        let selected = doc.text.slice_to_string(range.clone());
        let line_start = doc.text.line_to_char(doc.text.char_to_line(range.start));
        let indent: String = doc
            .text
            .slice_to_string(line_start..range.start)
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let tab = if formatting.insert_spaces {
            " ".repeat(formatting.tab_size as usize)
        } else {
            "\t".to_owned()
        };
        let body = body
            .replace('\t', &tab)
            .replace('\n', &format!("\n{indent}"));
        let variable = |name: &str| match name {
            "TM_SELECTED_TEXT" | "SELECTION" => Some(selected.clone()),
            _ => None,
        };
        let expansion = expand_snippet_fields(&body, &variable)
            .ok_or("the template is not valid snippet text")?;
        let proposal = EditProposal {
            kind: Default::default(),
            title: "Insert template".into(),
            source: ProposalSource::User,
            explanation: String::new(),
            evidence: Vec::new(),
            resources: Vec::new(),
            changes: vec![FileChange {
                target: ChangeTarget::Document {
                    id,
                    revision: doc.revision(),
                },
                edits: vec![TextChange::chars(range.clone(), expansion.text)],
            }],
        };
        self.apply_local(&proposal)?;
        self.start_snippet(id, range.start, expansion.caret, expansion.fields);
        Ok(())
    }
}
