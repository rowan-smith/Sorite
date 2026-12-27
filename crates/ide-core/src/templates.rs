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
//! Templates can also come in *sets*: each `templates/<set>.toml` in the
//! configuration folder holds `[[template]]` tables like the above, plus
//! an optional `description` and `enabled = false` to keep a set without
//! using it. Sets are read once, the first time a template is asked for,
//! bounded by [`MAX_SET_FILES`] files of [`MAX_SET_BYTES`]; a set that does
//! not parse is skipped and its error kept for [`Ide::template_sets`].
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

/// Template set files read (`templates/*.toml`, in name order).
pub const MAX_SET_FILES: usize = 32;
/// Largest set file read.
pub const MAX_SET_BYTES: usize = 256 * 1024;

/// One `templates/<set>.toml` file.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct SetFile {
    description: String,
    enabled: Option<bool>,
    template: Vec<Template>,
}

/// A template set as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateSet {
    /// The file name without `.toml`.
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub templates: Vec<Template>,
    /// Why the file was not used (too large, unreadable, not valid TOML).
    pub error: Option<String>,
}

/// The sets found in the configuration folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TemplateSets {
    pub sets: Vec<TemplateSet>,
    /// More than [`MAX_SET_FILES`] files: the rest were not read.
    pub truncated: bool,
}

/// Read the sets in `dir` (missing folder: none).
pub fn read_template_sets(dir: &std::path::Path) -> TemplateSets {
    let mut names: Vec<std::path::PathBuf> = match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "toml") && p.is_file())
            .collect(),
        Err(_) => return TemplateSets::default(),
    };
    names.sort();
    let truncated = names.len() > MAX_SET_FILES;
    let sets = names
        .into_iter()
        .take(MAX_SET_FILES)
        .map(|path| {
            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let parsed = crate::fsio::read_bounded(&path, MAX_SET_BYTES)
                .map_err(|e| e.to_string())
                .and_then(|(bytes, _)| {
                    String::from_utf8(bytes).map_err(|_| "not UTF-8 text".to_owned())
                })
                .and_then(|text| toml::from_str::<SetFile>(&text).map_err(|e| e.to_string()));
            match parsed {
                Ok(file) => TemplateSet {
                    name,
                    description: file.description,
                    enabled: file.enabled.unwrap_or(true),
                    templates: file.template,
                    error: None,
                },
                Err(error) => TemplateSet {
                    name,
                    description: String::new(),
                    enabled: false,
                    templates: Vec::new(),
                    error: Some(error),
                },
            }
        })
        .collect();
    TemplateSets { sets, truncated }
}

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
    /// The template sets in the configuration folder (read on first use).
    pub fn template_sets(&self) -> &TemplateSets {
        self.semantic
            .template_sets
            .get_or_init(|| read_template_sets(&self.paths.template_sets()))
    }

    /// The templates that apply to a document: the user's from
    /// `settings.toml`, then those of enabled sets in name order (together
    /// bounded by [`MAX_TEMPLATES`]), those of enabled extensions, then the
    /// built-in surround templates.
    fn template_bodies(&self, id: DocumentId) -> Vec<(String, String, String)> {
        let Some(doc) = self.documents.get(&id) else {
            return Vec::new();
        };
        let language = doc.language.as_str();
        let sets = self.template_sets();
        let mut out: Vec<(String, String, String)> = self
            .settings
            .template
            .iter()
            .chain(
                sets.sets
                    .iter()
                    .filter(|s| s.enabled)
                    .flat_map(|s| s.templates.iter()),
            )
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
        // One of the person's own with the same prefix stands in for an
        // extension's.
        let contributed: Vec<_> = self
            .supporting
            .templates
            .iter()
            .filter(|(t, files)| {
                t.languages.iter().any(|l| l == language)
                    && files.as_ref().is_none_or(|f| f.matches(&doc.path))
                    && !out.iter().any(|(prefix, _, _)| *prefix == t.prefix)
            })
            .map(|(t, _)| (t.prefix.clone(), t.body.clone(), t.description.clone()))
            .collect();
        out.extend(contributed);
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
            // Settings written on Windows.
            .replace("\r\n", "\n")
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
