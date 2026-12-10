//! Completion, hover and signature help from the core's language services
//! (`ide_core::semantics`). The core owns the popups' state: what is open,
//! the filtered completion list, the selected entry and when typing
//! triggers a request (replica updates run the same typing hooks as the
//! egui editor). The frontend asks for a request at a confirmed revision,
//! hears `semanticChanged` when anything it may show changed, and pulls the
//! state for its document. Offsets are UTF-16; answers are bounded.
//! Definition, references and code actions are asked for here too; their
//! results are handled in [`crate::navigation`].

use ide_core::languages::lsp::semantic::CompletionTrigger;
use ide_core::semantics::Hierarchy;
use serde::{Deserialize, Serialize};

use crate::diagnostics::bounded;
use crate::documents::parse_u64;
use crate::owner::Owner;
use crate::protocol::BridgeError;

/// Largest completion step accepted (one page in a long list).
pub const MAX_SELECT_DELTA: isize = 1000;
/// Code actions returned for one menu.
pub const MAX_CODE_ACTIONS: usize = 200;
pub const MAX_OCCURRENCES: usize = 1000;
/// Lines one `semantic_tokens` call may cover.
pub const MAX_TOKEN_LINES: usize = 5000;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum WireSemanticRequest {
    /// Completion at the caret (the explicit shortcut).
    Completion,
    /// Hover at a UTF-16 offset (pointer rest).
    Hover { at: usize },
    /// Signature help at the caret.
    SignatureHelp,
    /// Definition of the symbol at the caret: one result navigates,
    /// several become a location list.
    Definition,
    /// References to the symbol at the caret (a location list).
    References,
    /// Implementations of the symbol at the caret (navigates or a list).
    Implementations,
    /// Callers, callees, supertypes or subtypes of the symbol at the caret
    /// (a location list).
    Hierarchy { of: WireHierarchy },
    /// Code actions (quick fixes) at the selection.
    CodeActions,
    /// The server's code actions of one scope: refactorings at the
    /// selection, or the document's imports and fixes. A whole-document
    /// scope with one action goes to review at once.
    Actions { scope: WireActionScope },
    /// The document's outline (symbols); fetch it with `semantic_outline`
    /// once `outlineRevision` matches.
    Outline,
    /// Occurrences of the symbol at a UTF-16 offset.
    Occurrences { at: usize },
    /// The server's folding ranges.
    Folds,
    /// Inlay hints for UTF-16 `[from, to)` (the visible lines).
    InlayHints { from: usize, to: usize },
    /// Format UTF-16 `[from, to)` (the selection) with the server.
    FormatRange { from: usize, to: usize },
    /// Code lenses (resolved a few at a time; they arrive in `lenses`).
    CodeLenses,
    /// Semantic tokens (a delta when the server offers it); fetch them
    /// with `semantic_tokens` once `tokensRevision` matches.
    SemanticTokens,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WireActionScope {
    Refactor,
    Extract,
    Move,
    OrganizeImports,
    RemoveUnusedImports,
    FixAll,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WireHierarchy {
    IncomingCalls,
    OutgoingCalls,
    Supertypes,
    Subtypes,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SemanticReply {
    /// Sent; the answer arrives as `semanticChanged`.
    Requested,
    /// The document moved on since `revision`: the client syncs first.
    Stale,
    /// No language service can answer (no server, untrusted folder, not
    /// supported); `message` says why.
    Unavailable { message: String },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum WireSemanticAction {
    /// Move the completion selection (wraps around).
    Select {
        delta: isize,
    },
    /// Insert the selected completion. The edit reaches the editor as a
    /// backend change.
    Accept,
    CloseCompletion,
    CloseHover,
    CloseSignature,
    /// Choose entry `index` of the code-action menu: its edit is proposed
    /// for review (`reviewRequested`); nothing changes before that.
    ChooseCodeAction {
        index: usize,
    },
    CloseCodeActions,
    /// Run code lens `index` (allowlisted client commands only).
    RunLens {
        index: usize,
    },
    /// Replace UTF-16 `from..to` of the text at `revision` with template
    /// `index` of `semantic_templates` (the typed prefix, or the selection
    /// it surrounds). Refused when the text has moved on.
    ExpandTemplate {
        index: usize,
        revision: String,
        from: usize,
        to: usize,
    },
}

/// A live or surround template offered for a document.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireTemplate {
    /// Index for `expandTemplate`.
    pub index: usize,
    pub prefix: String,
    pub description: String,
    /// Wraps the selection (uses the selected text).
    pub surround: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireCodeAction {
    pub title: String,
    pub kind: Option<String>,
    pub preferred: bool,
    /// Why it cannot be chosen.
    pub disabled: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireCompletionEntry {
    pub label: String,
    pub kind: Option<String>,
    pub detail: Option<String>,
    pub documentation: Option<String>,
    pub deprecated: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireCompletion {
    /// Start of the completed word (UTF-16); the popup goes under it.
    pub anchor: usize,
    pub entries: Vec<WireCompletionEntry>,
    pub selected: usize,
    /// A request is still running (the list may change).
    pub loading: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireHover {
    /// The UTF-16 offset the hover was asked for.
    pub at: usize,
    /// Plain text (the core converts Markdown).
    pub text: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireSignature {
    pub label: String,
    /// The active parameter within `label`, UTF-16 `[from, to)`.
    #[cfg_attr(feature = "ts", ts(type = "[number, number] | null"))]
    pub active: Option<(usize, usize)>,
    pub documentation: Option<String>,
    /// e.g. "1/2" when there are overloads.
    pub overloads: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireOccurrence {
    /// UTF-16 `[from, to)`.
    pub from: usize,
    pub to: usize,
    pub write: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireLens {
    /// Index for `runLens`.
    pub index: usize,
    /// UTF-16 offset of the lens's range start (drawn above its line).
    pub at: usize,
    pub title: String,
    /// Clicking does something (an allowlisted client command).
    pub runnable: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireFold {
    /// 0-based lines: `startLine` stays visible, the rest up to `endLine` folds.
    pub start_line: u32,
    pub end_line: u32,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireInlayHint {
    /// UTF-16 offset the hint is drawn at.
    pub at: usize,
    pub label: String,
    /// `type`, `parameter` or none.
    pub kind: Option<String>,
    pub pad_left: bool,
    pub pad_right: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct WireOutlineEntry {
    pub name: String,
    pub detail: Option<String>,
    /// LSP symbol kind (1 file ... 26 type parameter).
    pub kind: u32,
    /// The whole symbol, UTF-16 `[from, to)`.
    pub from: usize,
    pub to: usize,
    /// Where its name starts (navigation target).
    pub name_at: usize,
    pub depth: usize,
}

/// Semantic tokens for some lines, flattened: four numbers per token
/// (UTF-16 start offset in the document, UTF-16 length, type index into
/// `types`, modifier bits indexing `modifiers`).
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireTokens {
    pub revision: String,
    pub types: Vec<String>,
    pub modifiers: Vec<String>,
    pub data: Vec<u32>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireOutline {
    /// The core revision the offsets belong to.
    pub revision: String,
    pub entries: Vec<WireOutlineEntry>,
    /// The server answered more than the bounds allow.
    pub truncated: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct SemanticState {
    /// The core revision the offsets belong to.
    pub revision: String,
    pub completion: Option<WireCompletion>,
    pub hover: Option<WireHover>,
    pub signature: Option<WireSignature>,
    /// The code-action menu at the selection (empty: none offered).
    pub code_actions: Option<Vec<WireCodeAction>>,
    /// Set when an outline for this revision is ready (`semantic_outline`).
    pub outline_revision: Option<String>,
    /// Occurrences of the symbol last asked about, for this revision.
    pub occurrences: Vec<WireOccurrence>,
    /// The server's folding ranges for this revision (`None`: not asked,
    /// not ready, or out of date: the editor folds by indentation).
    pub folds: Option<Vec<WireFold>>,
    /// Inlay hints for this revision, with the UTF-16 range they cover.
    #[cfg_attr(feature = "ts", ts(type = "[number, number] | null"))]
    pub hints_range: Option<(usize, usize)>,
    pub hints: Vec<WireInlayHint>,
    /// Set when semantic tokens for this revision are ready (`semantic_tokens`).
    pub tokens_revision: Option<String>,
    /// Code lenses with a title, for this revision (`None`: not ready).
    pub lenses: Option<Vec<WireLens>>,
    /// Tab stops of the snippet a completion just inserted at this
    /// revision, in visiting order (each stop lists every place it
    /// appears, as UTF-16 ranges; the last is the exit).
    #[cfg_attr(feature = "ts", ts(type = "Array<Array<[number, number]>> | null"))]
    pub snippet: Option<Vec<Vec<(usize, usize)>>>,
}

fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// Char range within `label` to UTF-16.
fn label_range(label: &str, range: std::ops::Range<usize>) -> (usize, usize) {
    let prefix: String = label.chars().take(range.start).collect();
    let part: String = label
        .chars()
        .skip(range.start)
        .take(range.end.saturating_sub(range.start))
        .collect();
    let from = utf16_len(&prefix);
    (from, from + utf16_len(&part))
}

impl Owner {
    pub fn semantic_request(
        &mut self,
        doc: &str,
        revision: &str,
        request: &WireSemanticRequest,
    ) -> Result<SemanticReply, BridgeError> {
        let id = self.document_id(doc)?;
        let revision = parse_u64(revision, "revision")?;
        let text = &self.ide.document(id).expect("exists").text;
        if text.revision().0 != revision {
            return Ok(SemanticReply::Stale);
        }
        let result = match request {
            WireSemanticRequest::Completion => {
                self.ide.request_completion(id, CompletionTrigger::Invoked)
            }
            WireSemanticRequest::Hover { at } => {
                let Some(offset) = text.checked_utf16_offset_to_char(*at) else {
                    return Err(BridgeError::invalid("hover offset"));
                };
                self.ide.request_hover(id, offset)
            }
            WireSemanticRequest::SignatureHelp => self.ide.request_signature_help(id, None, false),
            WireSemanticRequest::Definition => self.ide.goto_definition(id),
            WireSemanticRequest::References => self.ide.find_references(id),
            WireSemanticRequest::Implementations => self.ide.go_to_implementations(id),
            WireSemanticRequest::Hierarchy { of } => self.ide.show_hierarchy(
                id,
                match of {
                    WireHierarchy::IncomingCalls => Hierarchy::IncomingCalls,
                    WireHierarchy::OutgoingCalls => Hierarchy::OutgoingCalls,
                    WireHierarchy::Supertypes => Hierarchy::Supertypes,
                    WireHierarchy::Subtypes => Hierarchy::Subtypes,
                },
            ),
            WireSemanticRequest::CodeActions => self.ide.request_code_actions(id),
            WireSemanticRequest::Actions { scope } => {
                use ide_core::semantics::ActionScope as S;
                let scope = match scope {
                    WireActionScope::Refactor => S::Refactor,
                    WireActionScope::Extract => S::Extract,
                    WireActionScope::Move => S::Move,
                    WireActionScope::OrganizeImports => S::OrganizeImports,
                    WireActionScope::RemoveUnusedImports => S::RemoveUnusedImports,
                    WireActionScope::FixAll => S::FixAll,
                };
                self.ide.request_code_actions_in(id, scope)
            }
            WireSemanticRequest::Outline => self.ide.request_outline(id),
            WireSemanticRequest::Occurrences { at } => {
                let Some(offset) = text.checked_utf16_offset_to_char(*at) else {
                    return Err(BridgeError::invalid("occurrence offset"));
                };
                self.ide.request_occurrences(id, offset)
            }
            WireSemanticRequest::Folds => self.ide.request_folds(id),
            WireSemanticRequest::CodeLenses => self.ide.request_code_lenses(id),
            WireSemanticRequest::FormatRange { from, to } => {
                let (Some(a), Some(b)) = (
                    text.checked_utf16_offset_to_char(*from),
                    text.checked_utf16_offset_to_char(*to),
                ) else {
                    return Err(BridgeError::invalid("format range"));
                };
                self.ide.format_range(id, a..b)
            }
            WireSemanticRequest::SemanticTokens => self.ide.request_semantic_tokens(id),
            WireSemanticRequest::InlayHints { from, to } => {
                let (Some(a), Some(b)) = (
                    text.checked_utf16_offset_to_char(*from),
                    text.checked_utf16_offset_to_char(*to),
                ) else {
                    return Err(BridgeError::invalid("hint range"));
                };
                if a > b {
                    return Err(BridgeError::invalid("hint range"));
                }
                self.ide.request_inlay_hints(id, a..b)
            }
        };
        Ok(match result {
            Ok(()) => SemanticReply::Requested,
            Err(message) => SemanticReply::Unavailable {
                message: bounded(&message),
            },
        })
    }

    pub fn semantic_action(
        &mut self,
        doc: &str,
        action: &WireSemanticAction,
    ) -> Result<(), BridgeError> {
        let id = self.document_id(doc)?;
        let completion_here = self.ide.completion().is_some_and(|c| c.doc == id);
        match action {
            WireSemanticAction::Select { delta } => {
                if delta.unsigned_abs() > MAX_SELECT_DELTA.unsigned_abs() {
                    return Err(BridgeError::invalid("delta"));
                }
                if completion_here {
                    self.ide.completion_select(*delta);
                }
            }
            WireSemanticAction::Accept => {
                if completion_here {
                    self.ide
                        .completion_accept()
                        .map_err(|e| BridgeError::Refused(bounded(&e)))?;
                }
            }
            WireSemanticAction::CloseCompletion => {
                if completion_here {
                    self.ide.completion_close();
                }
            }
            WireSemanticAction::CloseHover => {
                if self.ide.hover().is_some_and(|h| h.doc == id) {
                    self.ide.clear_hover();
                }
            }
            WireSemanticAction::CloseSignature => {
                if self.ide.signature_help().is_some_and(|s| s.doc == id) {
                    self.ide.close_signature_help();
                }
            }
            WireSemanticAction::ChooseCodeAction { index } => {
                if self.ide.code_actions_document() != Some(id) {
                    return Err(BridgeError::NotFound("code actions".into()));
                }
                let events = self
                    .ide
                    .choose_code_action(*index)
                    .map_err(|e| BridgeError::Refused(bounded(&e)))?;
                self.handle_ide_events(events);
            }
            WireSemanticAction::ExpandTemplate {
                index,
                revision,
                from,
                to,
            } => {
                let revision = parse_u64(revision, "revision")?;
                let text = &self.ide.document(id).expect("exists").text;
                if text.revision().0 != revision {
                    return Err(BridgeError::Refused(
                        "the text changed before the template was inserted".into(),
                    ));
                }
                let (Some(a), Some(b)) = (
                    text.checked_utf16_offset_to_char(*from),
                    text.checked_utf16_offset_to_char(*to),
                ) else {
                    return Err(BridgeError::invalid("template range"));
                };
                self.ide
                    .expand_template(id, *index, a..b)
                    .map_err(|e| BridgeError::Refused(bounded(&e)))?;
                // The edit is the core's: send it (and the tab stops) now.
                self.pump();
            }
            WireSemanticAction::RunLens { index } => {
                self.ide
                    .run_code_lens(id, *index)
                    .map_err(|e| BridgeError::Refused(bounded(&e)))?;
            }
            WireSemanticAction::CloseCodeActions => {
                if self.ide.code_actions_document() == Some(id) {
                    self.ide.close_code_actions();
                }
            }
        }
        Ok(())
    }

    /// The live and surround templates for `doc`'s language (bounded).
    pub fn semantic_templates(&self, doc: &str) -> Result<Vec<WireTemplate>, BridgeError> {
        let id = self.document_id(doc)?;
        Ok(self
            .ide
            .templates_for(id)
            .into_iter()
            .map(|t| WireTemplate {
                index: t.index,
                prefix: t.prefix,
                description: bounded(&t.description),
                surround: t.surround,
            })
            .collect())
    }

    /// The outline of `doc` at its current revision (`None`: not ready or
    /// out of date; ask with the `outline` request).
    pub fn semantic_outline(&self, doc: &str) -> Result<Option<WireOutline>, BridgeError> {
        let id = self.document_id(doc)?;
        let text = &self.ide.document(id).expect("exists").text;
        let at = |c: usize| text.char_to_utf16_offset(c.min(text.len_chars()));
        Ok(self.ide.outline(id).map(|o| WireOutline {
            revision: o.revision.0.to_string(),
            entries: o
                .entries
                .iter()
                .map(|e| WireOutlineEntry {
                    name: bounded(&e.name),
                    detail: e.detail.as_deref().map(bounded),
                    kind: e.kind,
                    from: at(e.range.start),
                    to: at(e.range.end),
                    name_at: at(e.selection.start),
                    depth: e.depth,
                })
                .collect(),
            truncated: o.truncated,
        }))
    }

    /// Semantic tokens of lines `[from_line, to_line)` at the current
    /// revision (`None`: not ready or out of date).
    pub fn semantic_tokens(
        &self,
        doc: &str,
        from_line: usize,
        to_line: usize,
    ) -> Result<Option<WireTokens>, BridgeError> {
        let id = self.document_id(doc)?;
        if to_line < from_line || to_line - from_line > MAX_TOKEN_LINES {
            return Err(BridgeError::invalid("line range"));
        }
        let text = &self.ide.document(id).expect("exists").text;
        let Some(tokens) = self.ide.semantic_tokens(id) else {
            return Ok(None);
        };
        let lines = text.len_lines();
        let mut data = Vec::new();
        let (mut line, mut col) = (0usize, 0usize);
        for t in tokens.data.chunks_exact(5) {
            line += t[0] as usize;
            col = if t[0] == 0 {
                col + t[1] as usize
            } else {
                t[1] as usize
            };
            if line >= to_line || line >= lines {
                break;
            }
            if line < from_line || t[3] as usize >= tokens.types.len() {
                continue;
            }
            let first = text.line_to_char(line);
            let start = text.char_to_utf16_offset(first);
            let end_of_line = text.char_to_utf16_offset(first + text.line_len_chars(line));
            let (from, len) = (start + col, t[2] as usize);
            if from + len > end_of_line {
                continue; // multi-line or out of range: not drawn
            }
            data.extend([from as u32, len as u32, t[3], t[4]]);
        }
        Ok(Some(WireTokens {
            revision: tokens.revision.0.to_string(),
            types: tokens.types.iter().map(|t| bounded(t)).collect(),
            modifiers: tokens.modifiers.iter().map(|m| bounded(m)).collect(),
            data,
        }))
    }

    pub fn semantic_state(&self, doc: &str) -> Result<SemanticState, BridgeError> {
        let id = self.document_id(doc)?;
        Ok(self.state_of(id))
    }

    fn state_of(&self, id: ide_core::documents::DocumentId) -> SemanticState {
        let text = &self.ide.document(id).expect("exists").text;
        let completion = self
            .ide
            .completion()
            .filter(|c| c.doc == id)
            .map(|c| WireCompletion {
                anchor: text.char_to_utf16_offset(c.anchor.min(text.len_chars())),
                selected: c.selected,
                loading: c.loading,
                entries: c
                    .entries
                    .into_iter()
                    .map(|e| WireCompletionEntry {
                        label: bounded(&e.label),
                        kind: e.kind.map(str::to_owned),
                        detail: e.detail.as_deref().map(bounded),
                        documentation: e.documentation.as_deref().map(bounded),
                        deprecated: e.deprecated,
                    })
                    .collect(),
            });
        let hover = self.ide.hover().filter(|h| h.doc == id).map(|h| WireHover {
            at: text.char_to_utf16_offset(h.offset.min(text.len_chars())),
            text: bounded(&h.text),
        });
        let signature = self.ide.signature_help().filter(|s| s.doc == id).map(|s| {
            let label = bounded(&s.label);
            WireSignature {
                active: s.active.clone().map(|r| label_range(&label, r)),
                label,
                documentation: s.documentation.as_deref().map(bounded),
                overloads: s.overloads.clone(),
            }
        });
        let code_actions = (self.ide.code_actions_document() == Some(id))
            .then(|| self.ide.code_actions())
            .flatten()
            .map(|actions| {
                actions
                    .into_iter()
                    .take(MAX_CODE_ACTIONS)
                    .map(|a| WireCodeAction {
                        title: bounded(&a.title),
                        kind: a.kind,
                        preferred: a.preferred,
                        disabled: a.disabled.as_deref().map(bounded),
                    })
                    .collect()
            });
        let at = |c: usize| text.char_to_utf16_offset(c.min(text.len_chars()));
        let outline_revision = self.ide.outline(id).map(|o| o.revision.0.to_string());
        let occurrences = self
            .ide
            .occurrences(id)
            .map(|o| {
                o.ranges
                    .iter()
                    .take(MAX_OCCURRENCES)
                    .map(|(r, write)| WireOccurrence {
                        from: at(r.start),
                        to: at(r.end),
                        write: *write,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let folds = self.ide.folds(id).map(|f| {
            f.folds
                .iter()
                .map(|f| WireFold {
                    start_line: f.start_line,
                    end_line: f.end_line,
                })
                .collect()
        });
        let held = self.ide.inlay_hints(id);
        let hints_range = held.map(|h| (at(h.range.start), at(h.range.end)));
        let hints = held
            .map(|h| {
                h.hints
                    .iter()
                    .map(|h| WireInlayHint {
                        at: at(h.offset),
                        label: h.label.clone(),
                        kind: h.kind.clone(),
                        pad_left: h.pad_left,
                        pad_right: h.pad_right,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let tokens_revision = self
            .ide
            .semantic_tokens(id)
            .map(|t| t.revision.0.to_string());
        let lenses = self.ide.code_lenses(id).map(|items| {
            items
                .iter()
                .enumerate()
                .filter_map(|(index, l)| {
                    Some(WireLens {
                        index,
                        at: at(l.range.start),
                        title: bounded(l.title.as_deref()?),
                        runnable: l.runnable,
                    })
                })
                .collect()
        });
        let snippet = self.ide.snippet_fields(id).map(|f| {
            f.fields
                .iter()
                .map(|stop| stop.iter().map(|r| (at(r.start), at(r.end))).collect())
                .collect()
        });
        SemanticState {
            snippet,
            lenses,
            tokens_revision,
            folds,
            hints_range,
            hints,
            revision: text.revision().0.to_string(),
            completion,
            hover,
            signature,
            code_actions,
            outline_revision,
            occurrences,
        }
    }

    /// A summary of the semantic state the frontend can see. Tests use it
    /// to check that every change is marked as an invalidation.
    #[cfg(test)]
    pub(crate) fn semantic_fingerprint(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let docs = [
            self.ide.completion().map(|c| c.doc),
            self.ide.hover().map(|x| x.doc),
            self.ide.signature_help().map(|s| s.doc),
            self.ide.code_actions_document(),
            self.ide.outline_document(),
            self.ide.occurrences_document(),
            self.ide.folds_document(),
            self.ide.hints_document(),
            self.ide.tokens_document(),
            self.ide.lenses_document(),
            self.ide.snippet_document(),
        ];
        let mut any = false;
        for id in docs.into_iter().flatten() {
            if self.ide.document(id).is_some() {
                any = true;
                id.as_u64().hash(&mut h);
                self.state_of(id).hash(&mut h);
            }
        }
        // Nothing open is 0, as at the start.
        if any { h.finish() | 1 } else { 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_ranges_are_utf16() {
        assert_eq!(label_range("fn f(a: i32)", 5..11), (5, 11));
        assert_eq!(label_range("f(é😀, b)", 2..4), (2, 5));
    }
}
