//! Typed semantic requests (completion, hover, navigation, edits).
//!
//! Each request names its LSP method, builds its parameters, says which
//! server capability it needs, and decodes its answer. Answers are decoded
//! on the reader thread, so the UI thread only applies typed values. A
//! request the server did not advertise is refused before anything is sent:
//! the IDE never pretends a server supports something.
//!
//! Positions are UTF-16 (the only encoding negotiated). Ranges and edits are
//! returned as the server sent them; the core converts them strictly
//! against the document revision the request was made for.

use lsp_types::{
    CodeAction, CodeActionContext, CodeActionOrCommand, CodeActionParams,
    CodeActionProviderCapability, CodeActionTriggerKind, CompletionContext, CompletionItem,
    CompletionParams, CompletionResponse, CompletionTriggerKind, Diagnostic,
    DocumentFormattingParams, DocumentHighlight, DocumentHighlightKind, DocumentHighlightParams,
    DocumentSymbol, DocumentSymbolParams, DocumentSymbolResponse, FormattingOptions,
    GotoDefinitionParams, GotoDefinitionResponse, Hover, HoverParams, HoverProviderCapability,
    Location, OneOf, Position, PrepareRenameResponse, Range, ReferenceContext, ReferenceParams,
    RenameParams, ServerCapabilities, SignatureHelp, SignatureHelpContext, SignatureHelpParams,
    SignatureHelpTriggerKind, TextDocumentIdentifier, TextDocumentPositionParams, TextEdit, Uri,
    WorkspaceEdit, WorkspaceSymbolParams, WorkspaceSymbolResponse,
};
use serde_json::Value;

/// Most completion items kept from one answer; the rest are dropped and
/// the list is marked incomplete so the user can narrow it.
pub const MAX_COMPLETION_ITEMS: usize = 2_000;
/// Most locations kept from a definition or references answer.
pub const MAX_LOCATIONS: usize = 5_000;
/// Items kept from one hierarchy answer (callers, callees, supertypes or
/// subtypes of one item).
pub const MAX_HIERARCHY_ITEMS: usize = 1_000;
/// Most code actions kept from one answer.
pub const MAX_CODE_ACTIONS: usize = 200;
/// Most symbols kept from one workspace symbol answer.
pub const MAX_WORKSPACE_SYMBOLS: usize = 2_000;
/// Longest workspace symbol query sent to a server, in bytes.
pub const MAX_SYMBOL_QUERY: usize = 256;
/// Most outline symbols kept from one document symbol answer.
pub const MAX_OUTLINE_SYMBOLS: usize = 5_000;
/// Deepest outline nesting kept (deeper children are dropped).
pub const MAX_OUTLINE_DEPTH: usize = 32;
/// Most occurrences kept from one document highlight answer.
pub const MAX_HIGHLIGHTS: usize = 5_000;
/// Folding ranges kept from one answer.
pub const MAX_FOLDING_RANGES: usize = 5_000;
/// Inlay hints kept from one answer (they are asked for the visible lines).
pub const MAX_INLAY_HINTS: usize = 2_000;
/// Code lenses kept from one answer.
pub const MAX_CODE_LENSES: usize = 1_000;
/// Semantic token data kept (five numbers per token).
pub const MAX_SEMANTIC_TOKEN_DATA: usize = 5 * 200_000;
/// Longest inlay hint label kept, in chars.
pub const MAX_INLAY_LABEL: usize = 120;
/// Most edits accepted from a formatting answer.
pub const MAX_FORMAT_EDITS: usize = 50_000;

/// What kind of semantic request is outstanding (no payload, so pending
/// requests can be compared and cancelled by kind).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SemanticOp {
    Completion,
    CompletionResolve,
    Hover,
    SignatureHelp,
    Definition,
    References,
    Formatting,
    PrepareRename,
    Rename,
    CodeActions,
    CodeActionResolve,
    /// The Roslyn server's own request for the edit that fixes every
    /// occurrence in a scope; asked only for an action a provider's
    /// [`crate::refactoring::ActionGroups`] lists.
    CodeActionFixAll,
    /// `workspace/symbol`: not about one document; sent to each running
    /// server of the workspace.
    WorkspaceSymbols,
    /// `textDocument/documentSymbol`: the outline of one document.
    DocumentSymbols,
    /// `textDocument/documentHighlight`: occurrences of the symbol at a
    /// position in the same document.
    DocumentHighlight,
    /// `textDocument/foldingRange`: the server's foldable regions.
    FoldingRanges,
    /// `textDocument/inlayHint`: hints (types, parameter names) for a range.
    InlayHints,
    /// `textDocument/semanticTokens/full`.
    SemanticTokens,
    /// `textDocument/semanticTokens/full/delta`: changes since a result.
    SemanticTokensDelta,
    /// `textDocument/implementation`.
    Implementation,
    /// `textDocument/prepareCallHierarchy`, then incoming or outgoing calls.
    PrepareCallHierarchy,
    IncomingCalls,
    OutgoingCalls,
    /// `textDocument/prepareTypeHierarchy`, then supertypes or subtypes.
    PrepareTypeHierarchy,
    Supertypes,
    Subtypes,
    /// `textDocument/rangeFormatting`.
    RangeFormatting,
    /// `textDocument/codeLens`, then `codeLens/resolve` for lenses that
    /// arrive without a command.
    CodeLens,
    CodeLensResolve,
    /// `workspace/willRenameFiles`: the edits a file or folder move needs
    /// (P4-014). Not about one document; the document is ignored.
    WillRenameFiles,
    /// `experimental/ssr`: structural search and replace by meaning, a
    /// protocol extension (rust-analyzer's) offered by servers that set
    /// `experimental.ssr` (P4-019).
    StructuralReplace,
    /// `rust-analyzer/expandMacro`: the expansion of the macro call at a
    /// position, a protocol extension of rust-analyzer (P4-022).
    ExpandMacro,
    /// `textDocument/switchSourceHeader`: the header of a source file or
    /// the source of a header, as the compile database pairs them, a
    /// protocol extension of clangd (P4-022).
    SwitchSourceHeader,
    /// `textDocument/documentLink`: the files a document links to (a C or
    /// C++ file's resolved `#include`s).
    DocumentLinks,
    /// `textDocument/selectionRange`: the ranges around positions, for
    /// structural selection (P4-023).
    SelectionRanges,
    /// The query pipelines of a document, from Sorite's extension inside
    /// the server (ADR 0108 stage 2; `lsp::extension`).
    QueryFacts,
}

/// Marked under `experimental` for servers that answer
/// [`SemanticOp::ExpandMacro`] (they do not advertise it).
pub const EXPAND_MACRO_KEY: &str = "sorite.expandMacro";
/// Marked under `experimental` for servers that answer
/// [`SemanticOp::SwitchSourceHeader`].
pub const SWITCH_SOURCE_HEADER_KEY: &str = "sorite.switchSourceHeader";
/// Largest macro expansion kept, in bytes.
pub const MAX_EXPANSION: usize = 256 * 1024;

/// The experimental capability that offers [`SemanticOp::StructuralReplace`].
pub const SSR_KEY: &str = "ssr";

/// `typeHierarchyProvider` is not a field of `ServerCapabilities` in the
/// LSP types used here; the manager records it under this experimental key.
/// Most positions one selection-range answer is read for.
pub const MAX_SELECTION_POSITIONS: usize = 256;
/// Most ranges read around one position.
pub const MAX_SELECTION_DEPTH: usize = 64;

pub const TYPE_HIERARCHY_KEY: &str = "sorite.typeHierarchyProvider";

impl SemanticOp {
    /// Reads the whole solution, which can take half a minute in a large
    /// one. The person asked for it and can stop it, so it has no deadline
    /// (P4H-009): one that is cut off has to start from nothing.
    pub fn is_search(self) -> bool {
        matches!(
            self,
            SemanticOp::References
                | SemanticOp::Implementation
                | SemanticOp::IncomingCalls
                | SemanticOp::OutgoingCalls
                | SemanticOp::Supertypes
                | SemanticOp::Subtypes
                | SemanticOp::WorkspaceSymbols
                | SemanticOp::PrepareRename
                | SemanticOp::Rename
        )
    }

    pub fn method(self) -> &'static str {
        match self {
            SemanticOp::Completion => "textDocument/completion",
            SemanticOp::CompletionResolve => "completionItem/resolve",
            SemanticOp::Hover => "textDocument/hover",
            SemanticOp::SignatureHelp => "textDocument/signatureHelp",
            SemanticOp::Definition => "textDocument/definition",
            SemanticOp::References => "textDocument/references",
            SemanticOp::Formatting => "textDocument/formatting",
            SemanticOp::RangeFormatting => "textDocument/rangeFormatting",
            SemanticOp::PrepareRename => "textDocument/prepareRename",
            SemanticOp::Rename => "textDocument/rename",
            SemanticOp::CodeActions => "textDocument/codeAction",
            SemanticOp::CodeActionResolve => "codeAction/resolve",
            SemanticOp::CodeActionFixAll => "codeAction/resolveFixAll",
            SemanticOp::WorkspaceSymbols => "workspace/symbol",
            SemanticOp::DocumentSymbols => "textDocument/documentSymbol",
            SemanticOp::DocumentHighlight => "textDocument/documentHighlight",
            SemanticOp::FoldingRanges => "textDocument/foldingRange",
            SemanticOp::InlayHints => "textDocument/inlayHint",
            SemanticOp::SemanticTokens => "textDocument/semanticTokens/full",
            SemanticOp::SemanticTokensDelta => "textDocument/semanticTokens/full/delta",
            SemanticOp::Implementation => "textDocument/implementation",
            SemanticOp::PrepareCallHierarchy => "textDocument/prepareCallHierarchy",
            SemanticOp::IncomingCalls => "callHierarchy/incomingCalls",
            SemanticOp::OutgoingCalls => "callHierarchy/outgoingCalls",
            SemanticOp::PrepareTypeHierarchy => "textDocument/prepareTypeHierarchy",
            SemanticOp::Supertypes => "typeHierarchy/supertypes",
            SemanticOp::Subtypes => "typeHierarchy/subtypes",
            SemanticOp::CodeLens => "textDocument/codeLens",
            SemanticOp::CodeLensResolve => "codeLens/resolve",
            SemanticOp::WillRenameFiles => "workspace/willRenameFiles",
            SemanticOp::StructuralReplace => "experimental/ssr",
            SemanticOp::ExpandMacro => "rust-analyzer/expandMacro",
            SemanticOp::SwitchSourceHeader => "textDocument/switchSourceHeader",
            SemanticOp::DocumentLinks => "textDocument/documentLink",
            SemanticOp::SelectionRanges => "textDocument/selectionRange",
            SemanticOp::QueryFacts => super::extension::DISPATCH_DOCUMENT,
        }
    }

    /// User-facing name, for "not supported" messages.
    pub fn label(self) -> &'static str {
        match self {
            SemanticOp::Completion => "completion",
            SemanticOp::CompletionResolve => "completion details",
            SemanticOp::Hover => "hover",
            SemanticOp::SignatureHelp => "signature help",
            SemanticOp::Definition => "go to definition",
            SemanticOp::References => "find references",
            SemanticOp::Formatting => "formatting",
            SemanticOp::RangeFormatting => "selection formatting",
            SemanticOp::PrepareRename => "rename",
            SemanticOp::Rename => "rename",
            SemanticOp::CodeActions => "code actions",
            SemanticOp::CodeActionResolve => "code action details",
            SemanticOp::CodeActionFixAll => "fix all details",
            SemanticOp::WorkspaceSymbols => "workspace symbols",
            SemanticOp::DocumentSymbols => "outline",
            SemanticOp::DocumentHighlight => "occurrences",
            SemanticOp::FoldingRanges => "folding",
            SemanticOp::InlayHints => "inlay hints",
            SemanticOp::SemanticTokens | SemanticOp::SemanticTokensDelta => "semantic highlighting",
            SemanticOp::Implementation => "go to implementations",
            SemanticOp::PrepareCallHierarchy
            | SemanticOp::IncomingCalls
            | SemanticOp::OutgoingCalls => "call hierarchy",
            SemanticOp::PrepareTypeHierarchy | SemanticOp::Supertypes | SemanticOp::Subtypes => {
                "type hierarchy"
            }
            SemanticOp::CodeLens | SemanticOp::CodeLensResolve => "code lenses",
            SemanticOp::WillRenameFiles => "reference updates for moved files",
            SemanticOp::StructuralReplace => "structural search and replace",
            SemanticOp::ExpandMacro => "macro expansion",
            SemanticOp::SwitchSourceHeader => "header and source switching",
            SemanticOp::DocumentLinks => "includes",
            SemanticOp::SelectionRanges => "structural selection",
            SemanticOp::QueryFacts => "query analysis",
        }
    }

    /// Whether the server advertised this request. Explicit `false` means
    /// unsupported, as does absence.
    pub fn supported_by(self, caps: &ServerCapabilities) -> bool {
        fn one_of<T>(value: &Option<OneOf<bool, T>>) -> bool {
            matches!(value, Some(OneOf::Left(true) | OneOf::Right(_)))
        }
        match self {
            SemanticOp::Completion => caps.completion_provider.is_some(),
            SemanticOp::CompletionResolve => caps
                .completion_provider
                .as_ref()
                .is_some_and(|c| c.resolve_provider == Some(true)),
            SemanticOp::Hover => matches!(
                caps.hover_provider,
                Some(HoverProviderCapability::Simple(true) | HoverProviderCapability::Options(_))
            ),
            SemanticOp::SignatureHelp => caps.signature_help_provider.is_some(),
            SemanticOp::Definition => one_of(&caps.definition_provider),
            SemanticOp::References => one_of(&caps.references_provider),
            SemanticOp::CodeLens => caps.code_lens_provider.is_some(),
            SemanticOp::CodeLensResolve => caps
                .code_lens_provider
                .as_ref()
                .is_some_and(|c| c.resolve_provider == Some(true)),
            SemanticOp::Formatting => one_of(&caps.document_formatting_provider),
            SemanticOp::RangeFormatting => one_of(&caps.document_range_formatting_provider),
            SemanticOp::Rename => one_of(&caps.rename_provider),
            SemanticOp::PrepareRename => matches!(
                &caps.rename_provider,
                Some(OneOf::Right(options)) if options.prepare_provider == Some(true)
            ),
            SemanticOp::CodeActions => matches!(
                caps.code_action_provider,
                Some(
                    CodeActionProviderCapability::Simple(true)
                        | CodeActionProviderCapability::Options(_)
                )
            ),
            SemanticOp::CodeActionResolve | SemanticOp::CodeActionFixAll => matches!(
                &caps.code_action_provider,
                Some(CodeActionProviderCapability::Options(options))
                    if options.resolve_provider == Some(true)
            ),
            SemanticOp::WorkspaceSymbols => one_of(&caps.workspace_symbol_provider),
            SemanticOp::DocumentSymbols => one_of(&caps.document_symbol_provider),
            SemanticOp::DocumentHighlight => one_of(&caps.document_highlight_provider),
            SemanticOp::FoldingRanges => !matches!(
                caps.folding_range_provider,
                None | Some(lsp_types::FoldingRangeProviderCapability::Simple(false))
            ),
            SemanticOp::InlayHints => one_of(&caps.inlay_hint_provider),
            SemanticOp::SemanticTokens => token_options(caps).is_some_and(|o| {
                matches!(
                    o.full,
                    Some(lsp_types::SemanticTokensFullOptions::Bool(true))
                        | Some(lsp_types::SemanticTokensFullOptions::Delta { .. })
                )
            }),
            SemanticOp::Implementation => !matches!(
                caps.implementation_provider,
                None | Some(lsp_types::ImplementationProviderCapability::Simple(false))
            ),
            SemanticOp::PrepareCallHierarchy
            | SemanticOp::IncomingCalls
            | SemanticOp::OutgoingCalls => !matches!(
                caps.call_hierarchy_provider,
                None | Some(lsp_types::CallHierarchyServerCapability::Simple(false))
            ),
            SemanticOp::PrepareTypeHierarchy | SemanticOp::Supertypes | SemanticOp::Subtypes => {
                caps.experimental
                    .as_ref()
                    .is_some_and(|e| e.get(TYPE_HIERARCHY_KEY) == Some(&Value::Bool(true)))
            }
            SemanticOp::StructuralReplace => caps
                .experimental
                .as_ref()
                .is_some_and(|e| e.get(SSR_KEY) == Some(&Value::Bool(true))),
            SemanticOp::ExpandMacro => caps
                .experimental
                .as_ref()
                .is_some_and(|e| e.get(EXPAND_MACRO_KEY) == Some(&Value::Bool(true))),
            SemanticOp::SwitchSourceHeader => caps
                .experimental
                .as_ref()
                .is_some_and(|e| e.get(SWITCH_SOURCE_HEADER_KEY) == Some(&Value::Bool(true))),
            SemanticOp::QueryFacts => caps.experimental.as_ref().is_some_and(|e| {
                e.get(super::extension::QUERY_FACTS_KEY) == Some(&Value::Bool(true))
            }),
            SemanticOp::DocumentLinks => caps.document_link_provider.is_some(),
            SemanticOp::SelectionRanges => !matches!(
                caps.selection_range_provider,
                None | Some(lsp_types::SelectionRangeProviderCapability::Simple(false))
            ),
            SemanticOp::WillRenameFiles => caps
                .workspace
                .as_ref()
                .and_then(|w| w.file_operations.as_ref())
                .is_some_and(|f| f.will_rename.is_some()),
            SemanticOp::SemanticTokensDelta => token_options(caps).is_some_and(|o| {
                matches!(
                    o.full,
                    Some(lsp_types::SemanticTokensFullOptions::Delta { delta: Some(true) })
                )
            }),
        }
    }
}

fn token_options(caps: &ServerCapabilities) -> Option<&lsp_types::SemanticTokensOptions> {
    match caps.semantic_tokens_provider.as_ref()? {
        lsp_types::SemanticTokensServerCapabilities::SemanticTokensOptions(o) => Some(o),
        lsp_types::SemanticTokensServerCapabilities::SemanticTokensRegistrationOptions(o) => {
            Some(&o.semantic_tokens_options)
        }
    }
}

/// The locations argument of a lens command (`[uri, position, locations]`).
pub fn command_locations(command: &lsp_types::Command) -> Option<Vec<Location>> {
    let value = command.arguments.as_ref()?.get(2)?;
    serde_json::from_value(value.clone()).ok()
}

/// The server's token type and modifier names (the legend that token
/// numbers index), if it offers semantic tokens.
pub fn token_legend(caps: &ServerCapabilities) -> Option<(Vec<String>, Vec<String>)> {
    let legend = &token_options(caps)?.legend;
    Some((
        legend
            .token_types
            .iter()
            .map(|t| t.as_str().to_owned())
            .collect(),
        legend
            .token_modifiers
            .iter()
            .map(|m| m.as_str().to_owned())
            .collect(),
    ))
}

/// Apply a semantic tokens delta to `data`. Refused (the caller asks for
/// the whole set again) when an edit is out of range or overlaps another.
pub fn apply_token_edits(
    data: &mut Vec<u32>,
    mut edits: Vec<lsp_types::SemanticTokensEdit>,
) -> Result<(), String> {
    edits.sort_by_key(|e| e.start);
    let mut end = 0usize;
    for e in &edits {
        let (start, delete) = (e.start as usize, e.delete_count as usize);
        if start < end || start + delete > data.len() {
            return Err("a semantic tokens edit is out of range".into());
        }
        end = start + delete;
    }
    let inserted: usize = edits
        .iter()
        .map(|e| e.data.as_ref().map_or(0, Vec::len) * 5)
        .sum();
    if data.len() + inserted > MAX_SEMANTIC_TOKEN_DATA {
        return Err("too many semantic tokens".into());
    }
    for e in edits.into_iter().rev() {
        let flat: Vec<u32> = e
            .data
            .unwrap_or_default()
            .into_iter()
            .flat_map(|t| {
                [
                    t.delta_line,
                    t.delta_start,
                    t.length,
                    t.token_type,
                    t.token_modifiers_bitset,
                ]
            })
            .collect();
        let start = e.start as usize;
        data.splice(start..start + e.delete_count as usize, flat);
    }
    Ok(())
}

/// How completion was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompletionTrigger {
    /// Typing an identifier, or the manual shortcut.
    Invoked,
    /// A trigger character the server advertised.
    Character(String),
    /// Re-asking because the previous list was incomplete.
    Incomplete,
}

/// A semantic request with its payload.
#[derive(Debug, Clone, PartialEq)]
pub enum SemanticRequest {
    Completion {
        position: Position,
        trigger: CompletionTrigger,
    },
    CompletionResolve(Box<CompletionItem>),
    Hover {
        position: Position,
    },
    SignatureHelp {
        position: Position,
        trigger_character: Option<String>,
        is_retrigger: bool,
    },
    Definition {
        position: Position,
    },
    References {
        position: Position,
        include_declaration: bool,
    },
    Formatting {
        tab_size: u32,
        insert_spaces: bool,
    },
    RangeFormatting {
        range: Range,
        tab_size: u32,
        insert_spaces: bool,
    },
    PrepareRename {
        position: Position,
    },
    Rename {
        position: Position,
        new_name: String,
    },
    CodeActions {
        range: Range,
        diagnostics: Vec<Diagnostic>,
        /// Kinds asked for (`None`: every kind). Servers may ignore it,
        /// so callers filter the answer too.
        only: Option<Vec<String>>,
    },
    CodeActionResolve(Box<CodeAction>),
    /// An action with the `scope` to fix, as its provider made it.
    CodeActionFixAll(Value),
    /// Symbols matching `query` anywhere the server knows (its project and,
    /// for some servers, dependencies). The document is ignored.
    WorkspaceSymbols {
        query: String,
    },
    DocumentSymbols,
    DocumentHighlight {
        position: Position,
    },
    FoldingRanges,
    InlayHints {
        range: Range,
    },
    SemanticTokens,
    SemanticTokensDelta {
        previous: String,
    },
    Implementation {
        position: Position,
    },
    PrepareCallHierarchy {
        position: Position,
    },
    IncomingCalls(Box<lsp_types::CallHierarchyItem>),
    OutgoingCalls(Box<lsp_types::CallHierarchyItem>),
    PrepareTypeHierarchy {
        position: Position,
    },
    Supertypes(Box<lsp_types::TypeHierarchyItem>),
    Subtypes(Box<lsp_types::TypeHierarchyItem>),
    CodeLens,
    CodeLensResolve(Box<lsp_types::CodeLens>),
    /// Files or folders about to move, as `(old, new)` URIs.
    WillRenameFiles {
        files: Vec<(Uri, Uri)>,
    },
    /// A structural search-and-replace rule (`pattern ==>> template`),
    /// resolved from `position` in the document.
    StructuralReplace {
        query: String,
        position: Position,
    },
    ExpandMacro {
        position: Position,
    },
    SwitchSourceHeader,
    DocumentLinks,
    /// The ranges around each position, innermost first.
    SelectionRanges {
        positions: Vec<Position>,
    },
    /// Asked of the extension's `handler` with its own `message`.
    QueryFacts {
        handler: String,
        message: Value,
    },
}

impl SemanticRequest {
    pub fn op(&self) -> SemanticOp {
        match self {
            SemanticRequest::Completion { .. } => SemanticOp::Completion,
            SemanticRequest::CompletionResolve(_) => SemanticOp::CompletionResolve,
            SemanticRequest::Hover { .. } => SemanticOp::Hover,
            SemanticRequest::SignatureHelp { .. } => SemanticOp::SignatureHelp,
            SemanticRequest::Definition { .. } => SemanticOp::Definition,
            SemanticRequest::References { .. } => SemanticOp::References,
            SemanticRequest::Formatting { .. } => SemanticOp::Formatting,
            SemanticRequest::RangeFormatting { .. } => SemanticOp::RangeFormatting,
            SemanticRequest::PrepareRename { .. } => SemanticOp::PrepareRename,
            SemanticRequest::Rename { .. } => SemanticOp::Rename,
            SemanticRequest::CodeActions { .. } => SemanticOp::CodeActions,
            SemanticRequest::CodeActionResolve(_) => SemanticOp::CodeActionResolve,
            SemanticRequest::CodeActionFixAll(_) => SemanticOp::CodeActionFixAll,
            SemanticRequest::WorkspaceSymbols { .. } => SemanticOp::WorkspaceSymbols,
            SemanticRequest::DocumentSymbols => SemanticOp::DocumentSymbols,
            SemanticRequest::DocumentHighlight { .. } => SemanticOp::DocumentHighlight,
            SemanticRequest::FoldingRanges => SemanticOp::FoldingRanges,
            SemanticRequest::InlayHints { .. } => SemanticOp::InlayHints,
            SemanticRequest::SemanticTokens => SemanticOp::SemanticTokens,
            SemanticRequest::SemanticTokensDelta { .. } => SemanticOp::SemanticTokensDelta,
            SemanticRequest::Implementation { .. } => SemanticOp::Implementation,
            SemanticRequest::PrepareCallHierarchy { .. } => SemanticOp::PrepareCallHierarchy,
            SemanticRequest::IncomingCalls(_) => SemanticOp::IncomingCalls,
            SemanticRequest::OutgoingCalls(_) => SemanticOp::OutgoingCalls,
            SemanticRequest::PrepareTypeHierarchy { .. } => SemanticOp::PrepareTypeHierarchy,
            SemanticRequest::Supertypes(_) => SemanticOp::Supertypes,
            SemanticRequest::Subtypes(_) => SemanticOp::Subtypes,
            SemanticRequest::CodeLens => SemanticOp::CodeLens,
            SemanticRequest::CodeLensResolve(_) => SemanticOp::CodeLensResolve,
            SemanticRequest::WillRenameFiles { .. } => SemanticOp::WillRenameFiles,
            SemanticRequest::StructuralReplace { .. } => SemanticOp::StructuralReplace,
            SemanticRequest::ExpandMacro { .. } => SemanticOp::ExpandMacro,
            SemanticRequest::SwitchSourceHeader => SemanticOp::SwitchSourceHeader,
            SemanticRequest::DocumentLinks => SemanticOp::DocumentLinks,
            SemanticRequest::SelectionRanges { .. } => SemanticOp::SelectionRanges,
            SemanticRequest::QueryFacts { .. } => SemanticOp::QueryFacts,
        }
    }

    /// JSON parameters for `uri`.
    pub fn params(&self, uri: &Uri) -> Value {
        let document = || TextDocumentIdentifier { uri: uri.clone() };
        let at = |position: &Position| TextDocumentPositionParams {
            text_document: document(),
            position: *position,
        };
        let value = match self {
            SemanticRequest::Completion { position, trigger } => {
                let (trigger_kind, trigger_character) = match trigger {
                    CompletionTrigger::Invoked => (CompletionTriggerKind::INVOKED, None),
                    CompletionTrigger::Character(c) => {
                        (CompletionTriggerKind::TRIGGER_CHARACTER, Some(c.clone()))
                    }
                    CompletionTrigger::Incomplete => (
                        CompletionTriggerKind::TRIGGER_FOR_INCOMPLETE_COMPLETIONS,
                        None,
                    ),
                };
                serde_json::to_value(CompletionParams {
                    text_document_position: at(position),
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                    context: Some(CompletionContext {
                        trigger_kind,
                        trigger_character,
                    }),
                })
            }
            SemanticRequest::CompletionResolve(item) => serde_json::to_value(item),
            SemanticRequest::Hover { position } => serde_json::to_value(HoverParams {
                text_document_position_params: at(position),
                work_done_progress_params: Default::default(),
            }),
            SemanticRequest::SignatureHelp {
                position,
                trigger_character,
                is_retrigger,
            } => serde_json::to_value(SignatureHelpParams {
                context: Some(SignatureHelpContext {
                    trigger_kind: if trigger_character.is_some() {
                        SignatureHelpTriggerKind::TRIGGER_CHARACTER
                    } else {
                        SignatureHelpTriggerKind::INVOKED
                    },
                    trigger_character: trigger_character.clone(),
                    is_retrigger: *is_retrigger,
                    active_signature_help: None,
                }),
                text_document_position_params: at(position),
                work_done_progress_params: Default::default(),
            }),
            SemanticRequest::Definition { position } => {
                serde_json::to_value(GotoDefinitionParams {
                    text_document_position_params: at(position),
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                })
            }
            SemanticRequest::References {
                position,
                include_declaration,
            } => serde_json::to_value(ReferenceParams {
                text_document_position: at(position),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
                context: ReferenceContext {
                    include_declaration: *include_declaration,
                },
            }),
            SemanticRequest::Formatting {
                tab_size,
                insert_spaces,
            } => serde_json::to_value(DocumentFormattingParams {
                text_document: document(),
                options: FormattingOptions {
                    tab_size: *tab_size,
                    insert_spaces: *insert_spaces,
                    ..Default::default()
                },
                work_done_progress_params: Default::default(),
            }),
            SemanticRequest::RangeFormatting {
                range,
                tab_size,
                insert_spaces,
            } => serde_json::to_value(lsp_types::DocumentRangeFormattingParams {
                text_document: document(),
                range: *range,
                options: FormattingOptions {
                    tab_size: *tab_size,
                    insert_spaces: *insert_spaces,
                    ..Default::default()
                },
                work_done_progress_params: Default::default(),
            }),
            SemanticRequest::PrepareRename { position } => serde_json::to_value(at(position)),
            SemanticRequest::ExpandMacro { position } => serde_json::to_value(at(position)),
            SemanticRequest::SwitchSourceHeader => serde_json::to_value(document()),
            SemanticRequest::DocumentLinks => Ok(serde_json::json!({ "textDocument": document() })),
            SemanticRequest::QueryFacts { handler, message } => Ok(serde_json::json!({
                "textDocument": document(),
                "messageName": handler,
                "message": message.to_string(),
            })),
            SemanticRequest::SelectionRanges { positions } => {
                serde_json::to_value(lsp_types::SelectionRangeParams {
                    text_document: document(),
                    positions: positions.clone(),
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                })
            }
            SemanticRequest::StructuralReplace { query, position } => Ok(serde_json::json!({
                "query": query,
                "parseOnly": false,
                "textDocument": document(),
                "position": position,
                "selections": [],
            })),
            SemanticRequest::Rename { position, new_name } => serde_json::to_value(RenameParams {
                text_document_position: at(position),
                new_name: new_name.clone(),
                work_done_progress_params: Default::default(),
            }),
            SemanticRequest::CodeActions {
                range,
                diagnostics,
                only,
            } => serde_json::to_value(CodeActionParams {
                text_document: document(),
                range: *range,
                context: CodeActionContext {
                    diagnostics: diagnostics.clone(),
                    only: only.as_ref().map(|kinds| {
                        kinds
                            .iter()
                            .map(|k| lsp_types::CodeActionKind::from(k.clone()))
                            .collect()
                    }),
                    trigger_kind: Some(CodeActionTriggerKind::INVOKED),
                },
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            }),
            SemanticRequest::CodeActionResolve(action) => serde_json::to_value(action),
            SemanticRequest::CodeActionFixAll(action) => Ok(action.clone()),
            SemanticRequest::DocumentSymbols => serde_json::to_value(DocumentSymbolParams {
                text_document: document(),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            }),
            SemanticRequest::DocumentHighlight { position } => {
                serde_json::to_value(DocumentHighlightParams {
                    text_document_position_params: at(position),
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                })
            }
            SemanticRequest::CodeLens => serde_json::to_value(lsp_types::CodeLensParams {
                text_document: document(),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            }),
            SemanticRequest::CodeLensResolve(lens) => serde_json::to_value(lens),
            SemanticRequest::Implementation { position } => {
                serde_json::to_value(GotoDefinitionParams {
                    text_document_position_params: at(position),
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                })
            }
            SemanticRequest::PrepareCallHierarchy { position } => {
                serde_json::to_value(lsp_types::CallHierarchyPrepareParams {
                    text_document_position_params: at(position),
                    work_done_progress_params: Default::default(),
                })
            }
            SemanticRequest::IncomingCalls(item) => {
                serde_json::to_value(lsp_types::CallHierarchyIncomingCallsParams {
                    item: (**item).clone(),
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                })
            }
            SemanticRequest::OutgoingCalls(item) => {
                serde_json::to_value(lsp_types::CallHierarchyOutgoingCallsParams {
                    item: (**item).clone(),
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                })
            }
            SemanticRequest::PrepareTypeHierarchy { position } => {
                serde_json::to_value(lsp_types::TypeHierarchyPrepareParams {
                    text_document_position_params: at(position),
                    work_done_progress_params: Default::default(),
                })
            }
            SemanticRequest::Supertypes(item) => {
                serde_json::to_value(lsp_types::TypeHierarchySupertypesParams {
                    item: (**item).clone(),
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                })
            }
            SemanticRequest::Subtypes(item) => {
                serde_json::to_value(lsp_types::TypeHierarchySubtypesParams {
                    item: (**item).clone(),
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                })
            }
            SemanticRequest::SemanticTokens => {
                serde_json::to_value(lsp_types::SemanticTokensParams {
                    text_document: document(),
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                })
            }
            SemanticRequest::SemanticTokensDelta { previous } => {
                serde_json::to_value(lsp_types::SemanticTokensDeltaParams {
                    text_document: document(),
                    previous_result_id: previous.clone(),
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                })
            }
            SemanticRequest::FoldingRanges => serde_json::to_value(lsp_types::FoldingRangeParams {
                text_document: document(),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            }),
            SemanticRequest::InlayHints { range } => {
                serde_json::to_value(lsp_types::InlayHintParams {
                    text_document: document(),
                    range: *range,
                    work_done_progress_params: Default::default(),
                })
            }
            SemanticRequest::WillRenameFiles { files } => {
                serde_json::to_value(lsp_types::RenameFilesParams {
                    files: files
                        .iter()
                        .map(|(old, new)| lsp_types::FileRename {
                            old_uri: old.to_string(),
                            new_uri: new.to_string(),
                        })
                        .collect(),
                })
            }
            SemanticRequest::WorkspaceSymbols { query } => {
                let mut end = query.len().min(MAX_SYMBOL_QUERY);
                while !query.is_char_boundary(end) {
                    end -= 1;
                }
                serde_json::to_value(WorkspaceSymbolParams {
                    query: query[..end].to_owned(),
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                })
            }
        };
        value.unwrap_or(Value::Null)
    }
}

/// A decoded semantic answer.
#[derive(Debug, Clone)]
pub enum SemanticResponse {
    Completion {
        items: Vec<CompletionItem>,
        /// The server (or our item limit) says the list is partial: typing
        /// more should ask again.
        is_incomplete: bool,
    },
    CompletionItem(Box<CompletionItem>),
    Hover(Option<Hover>),
    SignatureHelp(Option<SignatureHelp>),
    Locations(Vec<Location>),
    TextEdits(Vec<TextEdit>),
    PrepareRename(Option<PrepareRenameResponse>),
    WorkspaceEdit(Option<WorkspaceEdit>),
    CodeActions(Vec<CodeActionOrCommand>),
    CodeAction(Box<CodeAction>),
    Symbols {
        symbols: Vec<SymbolMatch>,
        /// More than [`MAX_WORKSPACE_SYMBOLS`] arrived.
        truncated: bool,
    },
    Outline {
        symbols: Vec<OutlineSymbol>,
        /// Symbols were dropped (count or depth limit).
        truncated: bool,
    },
    Highlights(Vec<Occurrence>),
    /// For each asked position, the ranges around it, innermost first
    /// (at most [`MAX_SELECTION_DEPTH`] each).
    SelectionRanges(Vec<Vec<Range>>),
    /// Line ranges (0-based, inclusive) that fold, sorted by start.
    Folds(Vec<Fold>),
    Hints(Vec<Hint>),
    /// The whole token set: five numbers per token, as the server sent it.
    Tokens {
        result_id: Option<String>,
        data: Vec<u32>,
    },
    Lenses(Vec<lsp_types::CodeLens>),
    Lens(Box<lsp_types::CodeLens>),
    /// A macro's expansion: its name and the expanded text (clipped to
    /// [`MAX_EXPANSION`]); `None` when nothing expands at the position.
    Expansion(Option<(String, String)>),
    /// The server extension's answer, still to be checked against its
    /// contract.
    ExtensionAnswer(String),
    /// The item(s) at a position, for a hierarchy's second request.
    CallItems(Vec<lsp_types::CallHierarchyItem>),
    /// Type hierarchy items: the item(s) at a position, or an item's
    /// supertypes or subtypes.
    TypeItems(Vec<lsp_types::TypeHierarchyItem>),
    /// An item's callers (incoming) or callees (outgoing).
    CallEdges(Vec<CallEdge>),
    /// Changes to the previous set (apply with [`apply_token_edits`]).
    TokenEdits {
        result_id: Option<String>,
        edits: Vec<lsp_types::SemanticTokensEdit>,
    },
}

/// One foldable region: `start_line` stays visible, the lines after it up
/// to `end_line` (inclusive) fold.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Fold {
    pub start_line: u32,
    pub end_line: u32,
    /// `comment`, `imports`, `region` or none.
    pub kind: Option<String>,
}

/// One inlay hint, its label flattened to plain text.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Hint {
    pub position: Position,
    pub label: String,
    /// `type` or `parameter` (or none).
    pub kind: Option<String>,
    pub pad_left: bool,
    pub pad_right: bool,
}

fn tokens_response(
    result_id: Option<String>,
    tokens: Vec<lsp_types::SemanticToken>,
) -> Result<SemanticResponse, String> {
    if tokens.len() * 5 > MAX_SEMANTIC_TOKEN_DATA {
        return Err("too many semantic tokens".into());
    }
    let data = tokens
        .into_iter()
        .flat_map(|t| {
            [
                t.delta_line,
                t.delta_start,
                t.length,
                t.token_type,
                t.token_modifiers_bitset,
            ]
        })
        .collect();
    Ok(SemanticResponse::Tokens { result_id, data })
}

fn folds(list: Vec<lsp_types::FoldingRange>) -> Vec<Fold> {
    let mut out: Vec<Fold> = list
        .into_iter()
        .filter(|f| f.end_line > f.start_line)
        .take(MAX_FOLDING_RANGES)
        .map(|f| Fold {
            start_line: f.start_line,
            end_line: f.end_line,
            kind: f.kind.map(|k| match k {
                lsp_types::FoldingRangeKind::Comment => "comment".to_owned(),
                lsp_types::FoldingRangeKind::Imports => "imports".to_owned(),
                lsp_types::FoldingRangeKind::Region => "region".to_owned(),
            }),
        })
        .collect();
    // One fold per start line (the outermost), as editors show one marker.
    out.sort_by(|a, b| {
        (a.start_line, std::cmp::Reverse(a.end_line))
            .cmp(&(b.start_line, std::cmp::Reverse(b.end_line)))
    });
    out.dedup_by_key(|f| f.start_line);
    out
}

fn hints(list: Vec<lsp_types::InlayHint>) -> Vec<Hint> {
    list.into_iter()
        .take(MAX_INLAY_HINTS)
        .filter_map(|h| {
            let mut label = match h.label {
                lsp_types::InlayHintLabel::String(s) => s,
                lsp_types::InlayHintLabel::LabelParts(parts) => {
                    parts.into_iter().map(|p| p.value).collect()
                }
            };
            label.retain(|c| !c.is_control());
            if label.trim().is_empty() {
                return None;
            }
            if label.chars().count() > MAX_INLAY_LABEL {
                label = label.chars().take(MAX_INLAY_LABEL - 1).collect::<String>() + "…";
            }
            let kind = h.kind.and_then(|k| {
                if k == lsp_types::InlayHintKind::TYPE {
                    Some("type".to_owned())
                } else if k == lsp_types::InlayHintKind::PARAMETER {
                    Some("parameter".to_owned())
                } else {
                    None
                }
            });
            Some(Hint {
                position: h.position,
                label,
                kind,
                pad_left: h.padding_left == Some(true),
                pad_right: h.padding_right == Some(true),
            })
        })
        .collect()
}

/// One outline entry, flattened in document order with its depth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineSymbol {
    pub name: String,
    pub detail: Option<String>,
    /// LSP symbol kind number (1 = file ... 26 = type parameter).
    pub kind: u32,
    /// The whole symbol (for breadcrumbs: the symbols containing the caret).
    pub range: Range,
    /// Its name (where navigation goes).
    pub selection: Range,
    pub depth: usize,
}

/// One occurrence of the symbol under the caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Occurrence {
    pub range: Range,
    /// Written to (assignment) rather than read or plain text.
    pub write: bool,
}

fn symbol_kind_number(kind: lsp_types::SymbolKind) -> u32 {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_u64())
        .map_or(0, |n| n as u32)
}

/// Flatten a document symbol answer (hierarchical or the old flat form),
/// bounded by [`MAX_OUTLINE_SYMBOLS`] and [`MAX_OUTLINE_DEPTH`].
fn outline(response: Option<DocumentSymbolResponse>) -> (Vec<OutlineSymbol>, bool) {
    fn walk(list: Vec<DocumentSymbol>, depth: usize, out: &mut Vec<OutlineSymbol>, cut: &mut bool) {
        for s in list {
            if out.len() >= MAX_OUTLINE_SYMBOLS {
                *cut = true;
                return;
            }
            out.push(OutlineSymbol {
                name: s.name,
                detail: s.detail,
                kind: symbol_kind_number(s.kind),
                range: s.range,
                selection: s.selection_range,
                depth,
            });
            if let Some(children) = s.children {
                if depth + 1 >= MAX_OUTLINE_DEPTH {
                    *cut |= !children.is_empty();
                } else {
                    walk(children, depth + 1, out, cut);
                }
            }
        }
    }
    let mut out = Vec::new();
    let mut cut = false;
    match response {
        None => {}
        Some(DocumentSymbolResponse::Nested(list)) => walk(list, 0, &mut out, &mut cut),
        #[allow(deprecated)] // `deprecated` field of the old form
        Some(DocumentSymbolResponse::Flat(list)) => {
            cut = list.len() > MAX_OUTLINE_SYMBOLS;
            out.extend(
                list.into_iter()
                    .take(MAX_OUTLINE_SYMBOLS)
                    .map(|s| OutlineSymbol {
                        depth: usize::from(s.container_name.is_some()),
                        name: s.name,
                        detail: None,
                        kind: symbol_kind_number(s.kind),
                        range: s.location.range,
                        selection: s.location.range,
                    }),
            );
        }
    }
    (out, cut)
}

/// One `workspace/symbol` result, flattened from either answer form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolMatch {
    pub name: String,
    pub kind: lsp_types::SymbolKind,
    pub container: Option<String>,
    pub uri: Uri,
    /// Where the symbol starts; `None` when the server sent only a file
    /// (`WorkspaceLocation`) and the symbol needs resolving to find it.
    pub start: Option<Position>,
}

/// Decode the answer to `op`. A malformed answer is an error naming the
/// method; nothing partial is returned.
pub fn decode(op: SemanticOp, value: Value) -> Result<SemanticResponse, String> {
    fn parse<T: serde::de::DeserializeOwned>(op: SemanticOp, value: Value) -> Result<T, String> {
        serde_json::from_value(value)
            .map_err(|err| format!("malformed `{}` answer: {err}", op.method()))
    }
    Ok(match op {
        SemanticOp::Completion => {
            let (mut items, mut is_incomplete) =
                match parse::<Option<CompletionResponse>>(op, value)? {
                    None => (Vec::new(), false),
                    Some(CompletionResponse::Array(items)) => (items, false),
                    Some(CompletionResponse::List(list)) => (list.items, list.is_incomplete),
                };
            if items.len() > MAX_COMPLETION_ITEMS {
                items.truncate(MAX_COMPLETION_ITEMS);
                is_incomplete = true;
            }
            SemanticResponse::Completion {
                items,
                is_incomplete,
            }
        }
        SemanticOp::CompletionResolve => SemanticResponse::CompletionItem(parse(op, value)?),
        SemanticOp::Hover => SemanticResponse::Hover(parse(op, value)?),
        SemanticOp::SignatureHelp => SemanticResponse::SignatureHelp(parse(op, value)?),
        SemanticOp::Definition => {
            let mut locations = locations(parse(op, value)?);
            locations.truncate(MAX_LOCATIONS);
            SemanticResponse::Locations(locations)
        }
        SemanticOp::References => {
            let mut locations: Vec<Location> =
                parse::<Option<Vec<Location>>>(op, value)?.unwrap_or_default();
            locations.truncate(MAX_LOCATIONS);
            SemanticResponse::Locations(locations)
        }
        SemanticOp::Formatting | SemanticOp::RangeFormatting => {
            let edits: Vec<TextEdit> =
                parse::<Option<Vec<TextEdit>>>(op, value)?.unwrap_or_default();
            if edits.len() > MAX_FORMAT_EDITS {
                return Err(format!(
                    "the formatter returned {} edits, over the limit of {MAX_FORMAT_EDITS}",
                    edits.len()
                ));
            }
            SemanticResponse::TextEdits(edits)
        }
        SemanticOp::PrepareRename => SemanticResponse::PrepareRename(parse(op, value)?),
        SemanticOp::Rename | SemanticOp::WillRenameFiles | SemanticOp::StructuralReplace => {
            SemanticResponse::WorkspaceEdit(parse(op, value)?)
        }
        SemanticOp::CodeActions => {
            let mut actions: Vec<CodeActionOrCommand> =
                parse::<Option<Vec<CodeActionOrCommand>>>(op, value)?.unwrap_or_default();
            actions.truncate(MAX_CODE_ACTIONS);
            SemanticResponse::CodeActions(actions)
        }
        SemanticOp::CodeActionResolve | SemanticOp::CodeActionFixAll => {
            SemanticResponse::CodeAction(parse(op, value)?)
        }
        SemanticOp::DocumentSymbols => {
            let (symbols, truncated) = outline(parse(op, value)?);
            SemanticResponse::Outline { symbols, truncated }
        }
        SemanticOp::CodeLens => {
            let mut lenses: Vec<lsp_types::CodeLens> =
                parse::<Option<Vec<_>>>(op, value)?.unwrap_or_default();
            lenses.truncate(MAX_CODE_LENSES);
            SemanticResponse::Lenses(lenses)
        }
        SemanticOp::CodeLensResolve => SemanticResponse::Lens(parse(op, value)?),
        SemanticOp::ExpandMacro => {
            let expansion = match value {
                Value::Null => None,
                value => {
                    let name = value["name"].as_str().unwrap_or("macro").to_owned();
                    let mut text = value["expansion"]
                        .as_str()
                        .ok_or_else(|| "malformed `rust-analyzer/expandMacro` answer".to_owned())?
                        .to_owned();
                    if text.len() > MAX_EXPANSION {
                        let mut end = MAX_EXPANSION;
                        while !text.is_char_boundary(end) {
                            end -= 1;
                        }
                        text.truncate(end);
                        text.push_str("\n… (expansion cut at 256 KiB)");
                    }
                    Some((name, text))
                }
            };
            SemanticResponse::Expansion(expansion)
        }
        SemanticOp::QueryFacts => {
            SemanticResponse::ExtensionAnswer(super::extension::answer(&value)?)
        }
        SemanticOp::SwitchSourceHeader => {
            let target: Option<Uri> = parse(op, value)?;
            SemanticResponse::Locations(
                target
                    .map(|uri| Location::new(uri, Range::default()))
                    .into_iter()
                    .collect(),
            )
        }
        SemanticOp::SelectionRanges => {
            let list: Vec<lsp_types::SelectionRange> =
                parse::<Option<Vec<_>>>(op, value)?.unwrap_or_default();
            SemanticResponse::SelectionRanges(
                list.into_iter()
                    .take(MAX_SELECTION_POSITIONS)
                    .map(|first| {
                        let mut chain = Vec::new();
                        let mut next = Some(Box::new(first));
                        while let Some(range) = next {
                            if chain.len() >= MAX_SELECTION_DEPTH {
                                break;
                            }
                            chain.push(range.range);
                            next = range.parent;
                        }
                        chain
                    })
                    .collect(),
            )
        }
        SemanticOp::DocumentLinks => {
            let links: Vec<lsp_types::DocumentLink> =
                parse::<Option<Vec<_>>>(op, value)?.unwrap_or_default();
            let mut locations: Vec<Location> = links
                .into_iter()
                .filter_map(|l| l.target.map(|uri| Location::new(uri, Range::default())))
                .collect();
            locations.truncate(MAX_LOCATIONS);
            SemanticResponse::Locations(locations)
        }
        SemanticOp::Implementation => {
            let mut locations = locations(parse(op, value)?);
            locations.truncate(MAX_LOCATIONS);
            SemanticResponse::Locations(locations)
        }
        SemanticOp::PrepareCallHierarchy => SemanticResponse::CallItems(
            parse::<Option<Vec<lsp_types::CallHierarchyItem>>>(op, value)?.unwrap_or_default(),
        ),
        SemanticOp::PrepareTypeHierarchy => SemanticResponse::TypeItems(
            parse::<Option<Vec<lsp_types::TypeHierarchyItem>>>(op, value)?.unwrap_or_default(),
        ),
        // A hierarchy's next level: the items themselves, so a tree can
        // ask for their own next level ([`hierarchy_locations`] flattens
        // them into a list).
        SemanticOp::IncomingCalls => {
            let calls: Vec<lsp_types::CallHierarchyIncomingCall> =
                parse::<Option<Vec<_>>>(op, value)?.unwrap_or_default();
            let mut edges: Vec<CallEdge> = calls
                .into_iter()
                .map(|c| CallEdge {
                    item: c.from,
                    ranges: c.from_ranges,
                })
                .collect();
            edges.truncate(MAX_HIERARCHY_ITEMS);
            SemanticResponse::CallEdges(edges)
        }
        SemanticOp::OutgoingCalls => {
            let calls: Vec<lsp_types::CallHierarchyOutgoingCall> =
                parse::<Option<Vec<_>>>(op, value)?.unwrap_or_default();
            let mut edges: Vec<CallEdge> = calls
                .into_iter()
                .map(|c| CallEdge {
                    item: c.to,
                    ranges: c.from_ranges,
                })
                .collect();
            edges.truncate(MAX_HIERARCHY_ITEMS);
            SemanticResponse::CallEdges(edges)
        }
        SemanticOp::Supertypes | SemanticOp::Subtypes => {
            let mut items: Vec<lsp_types::TypeHierarchyItem> =
                parse::<Option<Vec<_>>>(op, value)?.unwrap_or_default();
            items.truncate(MAX_HIERARCHY_ITEMS);
            SemanticResponse::TypeItems(items)
        }
        SemanticOp::SemanticTokens | SemanticOp::SemanticTokensDelta => {
            let answer: Option<lsp_types::SemanticTokensFullDeltaResult> = parse(op, value)?;
            match answer {
                None => SemanticResponse::Tokens {
                    result_id: None,
                    data: Vec::new(),
                },
                Some(lsp_types::SemanticTokensFullDeltaResult::Tokens(t)) => {
                    tokens_response(t.result_id, t.data)?
                }
                Some(lsp_types::SemanticTokensFullDeltaResult::PartialTokensDelta { edits }) => {
                    SemanticResponse::TokenEdits {
                        result_id: None,
                        edits,
                    }
                }
                Some(lsp_types::SemanticTokensFullDeltaResult::TokensDelta(d)) => {
                    SemanticResponse::TokenEdits {
                        result_id: d.result_id,
                        edits: d.edits,
                    }
                }
            }
        }
        SemanticOp::FoldingRanges => SemanticResponse::Folds(folds(
            parse::<Option<Vec<lsp_types::FoldingRange>>>(op, value)?.unwrap_or_default(),
        )),
        SemanticOp::InlayHints => SemanticResponse::Hints(hints(
            parse::<Option<Vec<lsp_types::InlayHint>>>(op, value)?.unwrap_or_default(),
        )),
        SemanticOp::DocumentHighlight => {
            let list: Vec<DocumentHighlight> =
                parse::<Option<Vec<DocumentHighlight>>>(op, value)?.unwrap_or_default();
            SemanticResponse::Highlights(
                list.into_iter()
                    .take(MAX_HIGHLIGHTS)
                    .map(|h| Occurrence {
                        range: h.range,
                        write: h.kind == Some(DocumentHighlightKind::WRITE),
                    })
                    .collect(),
            )
        }
        SemanticOp::WorkspaceSymbols => {
            let mut symbols: Vec<SymbolMatch> =
                match parse::<Option<WorkspaceSymbolResponse>>(op, value)? {
                    None => Vec::new(),
                    #[allow(deprecated)] // `deprecated` field of the old form
                    Some(WorkspaceSymbolResponse::Flat(list)) => list
                        .into_iter()
                        .map(|s| SymbolMatch {
                            name: s.name,
                            kind: s.kind,
                            container: s.container_name,
                            uri: s.location.uri,
                            start: Some(s.location.range.start),
                        })
                        .collect(),
                    Some(WorkspaceSymbolResponse::Nested(list)) => list
                        .into_iter()
                        .map(|s| {
                            let (uri, start) = match s.location {
                                OneOf::Left(location) => (location.uri, Some(location.range.start)),
                                OneOf::Right(location) => (location.uri, None),
                            };
                            SymbolMatch {
                                name: s.name,
                                kind: s.kind,
                                container: s.container_name,
                                uri,
                                start,
                            }
                        })
                        .collect(),
                };
            let truncated = symbols.len() > MAX_WORKSPACE_SYMBOLS;
            symbols.truncate(MAX_WORKSPACE_SYMBOLS);
            SemanticResponse::Symbols { symbols, truncated }
        }
    })
}

/// Flatten every form of definition answer into locations.
/// One caller or callee of a call hierarchy item.
#[derive(Debug, Clone, PartialEq)]
pub struct CallEdge {
    /// The caller (incoming) or the callee (outgoing).
    pub item: lsp_types::CallHierarchyItem,
    /// The call sites: in the caller's file for incoming calls, in the
    /// asked item's file for outgoing calls.
    pub ranges: Vec<lsp_types::Range>,
}

/// A hierarchy answer as a flat location list: callers are each call site
/// in the caller's file, callees and types where they are declared. Any
/// other answer is returned as it is.
pub fn hierarchy_locations(op: SemanticOp, response: SemanticResponse) -> SemanticResponse {
    let mut out: Vec<Location> = match (op, response) {
        (SemanticOp::IncomingCalls, SemanticResponse::CallEdges(edges)) => edges
            .into_iter()
            .flat_map(|edge| {
                let ranges = if edge.ranges.is_empty() {
                    vec![edge.item.selection_range]
                } else {
                    edge.ranges
                };
                let uri = edge.item.uri;
                ranges.into_iter().map(move |range| Location {
                    uri: uri.clone(),
                    range,
                })
            })
            .collect(),
        (SemanticOp::OutgoingCalls, SemanticResponse::CallEdges(edges)) => edges
            .into_iter()
            .map(|edge| Location {
                uri: edge.item.uri,
                range: edge.item.selection_range,
            })
            .collect(),
        (SemanticOp::Supertypes | SemanticOp::Subtypes, SemanticResponse::TypeItems(items)) => {
            items
                .into_iter()
                .map(|t| Location {
                    uri: t.uri,
                    range: t.selection_range,
                })
                .collect()
        }
        (_, other) => return other,
    };
    out.truncate(MAX_LOCATIONS);
    SemanticResponse::Locations(out)
}

pub fn locations(response: Option<GotoDefinitionResponse>) -> Vec<Location> {
    match response {
        None => Vec::new(),
        Some(GotoDefinitionResponse::Scalar(location)) => vec![location],
        Some(GotoDefinitionResponse::Array(locations)) => locations,
        Some(GotoDefinitionResponse::Link(links)) => links
            .into_iter()
            .map(|link| Location::new(link.target_uri, link.target_selection_range))
            .collect(),
    }
}

/// Characters that start completion or signature help, as advertised.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TriggerCharacters {
    pub completion: Vec<String>,
    pub signature: Vec<String>,
    pub signature_retrigger: Vec<String>,
}

impl TriggerCharacters {
    pub fn from_capabilities(caps: &ServerCapabilities) -> Self {
        let bounded = |list: Option<&Vec<String>>| -> Vec<String> {
            list.into_iter()
                .flatten()
                .filter(|s| !s.is_empty() && s.chars().count() == 1)
                .take(32)
                .cloned()
                .collect()
        };
        Self {
            completion: bounded(
                caps.completion_provider
                    .as_ref()
                    .and_then(|c| c.trigger_characters.as_ref()),
            ),
            signature: bounded(
                caps.signature_help_provider
                    .as_ref()
                    .and_then(|s| s.trigger_characters.as_ref()),
            ),
            signature_retrigger: bounded(
                caps.signature_help_provider
                    .as_ref()
                    .and_then(|s| s.retrigger_characters.as_ref()),
            ),
        }
    }
}

/// Text of a snippet (`insertTextFormat: 2`) with its syntax removed, and
/// the char offset of the final caret (`$0`, else the first tab stop, else
/// the end).
///
/// Supported subset: tab stops (`$1`, `${1}`), placeholders (`${1:text}`,
/// nested), choices (`${1|a,b|}`: the first choice), variables (`$NAME`,
/// `${NAME:default}`: the default or nothing) and `\` escapes. Tab-stop
/// navigation and linked editing are not supported: the user gets plain
/// text with the caret at the final stop. Malformed input returns `None`,
/// and the caller falls back to the item's label.
pub fn expand_snippet(snippet: &str) -> Option<(String, usize)> {
    expand_snippet_fields(snippet, &|_| None).map(|e| (e.text, e.caret))
}

/// A snippet expanded with its tab stops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetExpansion {
    pub text: String,
    /// Where the caret goes when there are no fields to visit (char offset).
    pub caret: usize,
    /// Tab stops in visiting order (1, 2, … then 0): each is every place
    /// that stop appears (linked), as char ranges in `text`.
    pub fields: Vec<Vec<std::ops::Range<usize>>>,
}

/// Bounded number of tab stops kept per snippet.
pub const MAX_SNIPPET_FIELDS: usize = 64;

/// Expand a snippet keeping its tab stops; `variable` gives values for
/// `$NAME` (for example `TM_SELECTED_TEXT`), `None` uses the default.
pub fn expand_snippet_fields(
    snippet: &str,
    variable: &dyn Fn(&str) -> Option<String>,
) -> Option<SnippetExpansion> {
    struct Parser<'a> {
        chars: std::iter::Peekable<std::str::Chars<'a>>,
        out: String,
        len: usize,
        final_stop: Option<usize>,
        first_stop: Option<(u32, usize)>,
        stops: Vec<(u32, usize, usize)>,
        variable: &'a dyn Fn(&str) -> Option<String>,
    }
    impl Parser<'_> {
        fn push(&mut self, c: char) {
            self.out.push(c);
            self.len += 1;
        }
        fn stop(&mut self, n: u32) {
            if n == 0 {
                self.final_stop.get_or_insert(self.len);
            } else if self.first_stop.is_none_or(|(m, _)| n < m) {
                self.first_stop = Some((n, self.len));
            }
        }
        fn number(&mut self) -> Option<u32> {
            let mut digits = String::new();
            while let Some(c) = self.chars.peek().copied().filter(char::is_ascii_digit) {
                digits.push(c);
                self.chars.next();
            }
            digits.parse().ok()
        }
        fn name(&mut self) -> String {
            let mut name = String::new();
            while let Some(c) = self
                .chars
                .peek()
                .copied()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            {
                name.push(c);
                self.chars.next();
            }
            name
        }
        /// Text until the closing `}` (consumed), at nesting depth `depth`.
        fn body(&mut self, depth: usize) -> Option<()> {
            if depth > 16 {
                return None;
            }
            loop {
                match self.chars.next()? {
                    '}' => return Some(()),
                    '\\' => {
                        let c = self.chars.next()?;
                        self.push(c);
                    }
                    '$' => self.dollar(depth + 1)?,
                    c => self.push(c),
                }
            }
        }
        fn dollar(&mut self, depth: usize) -> Option<()> {
            match self.chars.peek().copied() {
                Some(c) if c.is_ascii_digit() => {
                    let n = self.number()?;
                    self.stop(n);
                    self.stops.push((n, self.len, self.len));
                }
                Some('{') => {
                    self.chars.next();
                    if self.chars.peek().is_some_and(char::is_ascii_digit) {
                        let n = self.number()?;
                        self.stop(n);
                        let start = self.len;
                        match self.chars.next()? {
                            '}' => {}
                            ':' => self.body(depth)?,
                            '|' => {
                                let mut first = true;
                                loop {
                                    match self.chars.next()? {
                                        '|' => break,
                                        ',' => first = false,
                                        '\\' => {
                                            let c = self.chars.next()?;
                                            if first {
                                                self.push(c);
                                            }
                                        }
                                        c if first => self.push(c),
                                        _ => {}
                                    }
                                }
                                if self.chars.next()? != '}' {
                                    return None;
                                }
                            }
                            _ => return None,
                        }
                        self.stops.push((n, start, self.len));
                    } else {
                        let name = self.name();
                        if name.is_empty() {
                            return None;
                        }
                        let value = (self.variable)(&name);
                        match self.chars.next()? {
                            '}' => {}
                            ':' if value.is_some() => {
                                // Skip the default: the variable has a value.
                                let before = (self.out.clone(), self.len, self.stops.len());
                                self.body(depth)?;
                                (self.out, self.len) = (before.0, before.1);
                                self.stops.truncate(before.2);
                            }
                            ':' => self.body(depth)?,
                            _ => return None, // transforms are not supported
                        }
                        for c in value.unwrap_or_default().chars() {
                            self.push(c);
                        }
                    }
                }
                Some(c) if c.is_ascii_alphabetic() || c == '_' => {
                    let name = self.name();
                    for c in (self.variable)(&name).unwrap_or_default().chars() {
                        self.push(c);
                    }
                }
                _ => self.push('$'),
            }
            Some(())
        }
    }
    let mut parser = Parser {
        chars: snippet.chars().peekable(),
        out: String::new(),
        len: 0,
        final_stop: None,
        first_stop: None,
        stops: Vec::new(),
        variable,
    };
    while let Some(c) = parser.chars.next() {
        match c {
            '\\' => match parser.chars.next() {
                Some(c) => parser.push(c),
                None => parser.push('\\'),
            },
            '$' => parser.dollar(0)?,
            c => parser.push(c),
        }
    }
    mirror_placeholders(&mut parser.out, &mut parser.stops);
    if !parser.stops.is_empty() {
        // Positions after mirroring (the first `$0`, the first lowest stop).
        parser.final_stop = parser.stops.iter().find(|s| s.0 == 0).map(|s| s.1);
        parser.first_stop = parser
            .stops
            .iter()
            .filter(|s| s.0 != 0)
            .min_by_key(|s| s.0)
            .map(|s| (s.0, s.1));
    }
    let caret = parser
        .final_stop
        .or(parser.first_stop.map(|(_, at)| at))
        .unwrap_or(parser.len);
    // Group by stop number: 1, 2, … then 0 (the final stop).
    let mut numbers: Vec<u32> = parser.stops.iter().map(|s| s.0).collect();
    numbers.sort_by_key(|n| (*n == 0, *n));
    numbers.dedup();
    numbers.truncate(MAX_SNIPPET_FIELDS);
    let fields = numbers
        .into_iter()
        .map(|n| {
            parser
                .stops
                .iter()
                .filter(|s| s.0 == n)
                .map(|s| s.1..s.2)
                .collect()
        })
        .collect();
    Some(SnippetExpansion {
        text: parser.out,
        caret,
        fields,
    })
}

/// An empty `$n` repeats the placeholder text of `${n:…}` (so linked
/// stops start equal). `stops` are (number, start, end) in parse order,
/// as char offsets in `out`; they are moved past the inserted text.
fn mirror_placeholders(out: &mut String, stops: &mut [(u32, usize, usize)]) {
    let chars: Vec<char> = out.chars().collect();
    let placeholder = |n: u32| {
        stops
            .iter()
            .find(|s| s.0 == n && s.2 > s.1)
            .map(|s| chars[s.1..s.2.min(chars.len())].iter().collect::<String>())
    };
    // (position, stop index, text)
    let mut inserts: Vec<(usize, usize, String)> = stops
        .iter()
        .enumerate()
        .filter(|(_, s)| s.0 != 0 && s.1 == s.2)
        .filter_map(|(i, s)| placeholder(s.0).map(|text| (s.1, i, text)))
        .collect();
    if inserts.is_empty() {
        return;
    }
    inserts.sort_by_key(|(at, i, _)| (*at, *i));
    // Text inserted before position `at` for stop `k` (ties: by parse order).
    let shift = |at: usize, k: usize| -> usize {
        inserts
            .iter()
            .filter(|(p, i, _)| *p < at || (*p == at && *i < k))
            .map(|(_, _, t)| t.chars().count())
            .sum()
    };
    let moved: Vec<(usize, usize)> = stops
        .iter()
        .enumerate()
        .map(|(k, s)| {
            let start = s.1 + shift(s.1, k);
            let filled = inserts
                .iter()
                .find(|(_, i, _)| *i == k)
                .map_or(0, |(_, _, t)| t.chars().count());
            // An enclosing placeholder grows with what is inserted inside it.
            let end = if s.2 > s.1 {
                s.2 + shift(s.2, 0)
            } else {
                start + filled
            };
            (start, end)
        })
        .collect();
    let mut text = String::with_capacity(out.len());
    let mut next = inserts.iter().peekable();
    for (pos, c) in chars.iter().enumerate() {
        while let Some((_, _, t)) = next.next_if(|(p, _, _)| *p == pos) {
            text.push_str(t);
        }
        text.push(*c);
    }
    for (_, _, t) in next {
        text.push_str(t);
    }
    *out = text;
    for (s, (start, end)) in stops.iter_mut().zip(moved) {
        s.1 = start;
        s.2 = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::{CompletionOptions, RenameOptions, SignatureHelpOptions};

    #[test]
    fn snippets_expand_to_text_and_a_final_caret() {
        assert_eq!(expand_snippet("foo($1)$0"), Some(("foo()".into(), 5)));
        assert_eq!(
            expand_snippet("foo(${1:x}, ${2:y})"),
            Some(("foo(x, y)".into(), 4))
        );
        assert_eq!(expand_snippet("${1|a,b|} end"), Some(("a end".into(), 0)));
        assert_eq!(
            expand_snippet("${TM_FILENAME:file}.rs"),
            Some(("file.rs".into(), 7))
        );
        assert_eq!(expand_snippet("\\$1 cost"), Some(("$1 cost".into(), 7)));
        assert_eq!(
            expand_snippet("${1:outer ${2:inner}}"),
            Some(("outer inner".into(), 0))
        );
        assert_eq!(expand_snippet("é${0}ü"), Some(("éü".into(), 1)));
        // Malformed or unsupported: refused, not guessed.
        assert_eq!(expand_snippet("${1:unclosed"), None);
        assert_eq!(expand_snippet("${VAR/(.*)/x/}"), None);
    }

    #[test]
    fn explicit_false_capabilities_are_unsupported() {
        let mut caps = ServerCapabilities {
            hover_provider: Some(HoverProviderCapability::Simple(false)),
            definition_provider: Some(OneOf::Left(false)),
            rename_provider: Some(OneOf::Left(true)),
            ..Default::default()
        };
        assert!(!SemanticOp::Hover.supported_by(&caps));
        assert!(!SemanticOp::Definition.supported_by(&caps));
        assert!(SemanticOp::Rename.supported_by(&caps));
        assert!(!SemanticOp::PrepareRename.supported_by(&caps));
        assert!(!SemanticOp::Completion.supported_by(&caps));
        caps.rename_provider = Some(OneOf::Right(RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: Default::default(),
        }));
        caps.completion_provider = Some(CompletionOptions {
            trigger_characters: Some(vec![".".into(), "::".into(), String::new()]),
            ..Default::default()
        });
        caps.signature_help_provider = Some(SignatureHelpOptions {
            trigger_characters: Some(vec!["(".into(), ",".into()]),
            ..Default::default()
        });
        assert!(SemanticOp::PrepareRename.supported_by(&caps));
        assert!(SemanticOp::Completion.supported_by(&caps));
        assert!(!SemanticOp::CompletionResolve.supported_by(&caps));
        let triggers = TriggerCharacters::from_capabilities(&caps);
        assert_eq!(
            triggers.completion,
            vec!["."],
            "multi-char and empty triggers ignored"
        );
        assert_eq!(triggers.signature, vec!["(", ","]);
    }

    #[test]
    fn malformed_answers_are_errors_and_limits_hold() {
        let err = decode(SemanticOp::Hover, serde_json::json!({ "contents": 5 })).unwrap_err();
        assert!(err.contains("textDocument/hover"), "{err}");
        let items: Vec<Value> = (0..MAX_COMPLETION_ITEMS + 5)
            .map(|i| serde_json::json!({ "label": format!("item{i}") }))
            .collect();
        match decode(SemanticOp::Completion, Value::Array(items)).unwrap() {
            SemanticResponse::Completion {
                items,
                is_incomplete,
            } => {
                assert_eq!(items.len(), MAX_COMPLETION_ITEMS);
                assert!(is_incomplete);
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            decode(SemanticOp::References, Value::Null).unwrap(),
            SemanticResponse::Locations(l) if l.is_empty()
        ));
    }

    #[test]
    fn workspace_symbols_decode_both_forms_and_are_bounded() {
        let flat = serde_json::json!([{ "name": "a", "kind": 12,
            "location": { "uri": "file:///w/a.rs",
                          "range": { "start": { "line": 1, "character": 2 },
                                     "end": { "line": 1, "character": 3 } } } }]);
        let SemanticResponse::Symbols { symbols, truncated } =
            decode(SemanticOp::WorkspaceSymbols, flat).unwrap()
        else {
            panic!()
        };
        assert!(!truncated);
        assert_eq!(symbols[0].start, Some(Position::new(1, 2)));
        let nested = serde_json::json!([{ "name": "b", "kind": 5, "containerName": "m",
            "location": { "uri": "file:///w/b.rs" } }]);
        let SemanticResponse::Symbols { symbols, .. } =
            decode(SemanticOp::WorkspaceSymbols, nested).unwrap()
        else {
            panic!()
        };
        assert_eq!(
            (symbols[0].start, symbols[0].container.as_deref()),
            (None, Some("m"))
        );
        let many: Vec<_> = (0..MAX_WORKSPACE_SYMBOLS + 5)
            .map(|n| {
                serde_json::json!({ "name": format!("s{n}"), "kind": 12,
                "location": { "uri": "file:///w/a.rs" } })
            })
            .collect();
        let SemanticResponse::Symbols { symbols, truncated } =
            decode(SemanticOp::WorkspaceSymbols, Value::Array(many)).unwrap()
        else {
            panic!()
        };
        assert!(truncated);
        assert_eq!(symbols.len(), MAX_WORKSPACE_SYMBOLS);
        let long = "é".repeat(MAX_SYMBOL_QUERY);
        let params =
            SemanticRequest::WorkspaceSymbols { query: long }.params(&"file:///w".parse().unwrap());
        assert!(params["query"].as_str().unwrap().len() <= MAX_SYMBOL_QUERY);
    }

    #[test]
    fn folds_keep_the_outermost_per_line_and_hints_are_bounded_plain_text() {
        let value = serde_json::json!([
            { "startLine": 3, "endLine": 4 },
            { "startLine": 1, "endLine": 9, "kind": "comment" },
            { "startLine": 1, "endLine": 5 },
            { "startLine": 7, "endLine": 7 },
        ]);
        let SemanticResponse::Folds(f) = decode(SemanticOp::FoldingRanges, value).unwrap() else {
            panic!("folds");
        };
        let lines: Vec<_> = f.iter().map(|f| (f.start_line, f.end_line)).collect();
        assert_eq!(lines, [(1, 9), (3, 4)]);
        assert_eq!(f[0].kind.as_deref(), Some("comment"));

        let long = "x".repeat(MAX_INLAY_LABEL * 2);
        let value = serde_json::json!([
            { "position": { "line": 0, "character": 1 }, "label": "a\u{1b}[31m", "kind": 2 },
            { "position": { "line": 0, "character": 2 }, "label": "  " },
            { "position": { "line": 0, "character": 3 }, "label": [{ "value": long }] },
        ]);
        let SemanticResponse::Hints(h) = decode(SemanticOp::InlayHints, value).unwrap() else {
            panic!("hints");
        };
        assert_eq!(h.len(), 2, "blank labels are dropped");
        assert_eq!(h[0].label, "a[31m", "control characters are removed");
        assert_eq!(h[0].kind.as_deref(), Some("parameter"));
        assert_eq!(h[1].label.chars().count(), MAX_INLAY_LABEL);
    }

    #[test]
    fn token_edits_apply_in_order_and_refuse_bad_ranges() {
        let tok = |n: u32| lsp_types::SemanticToken {
            delta_line: n,
            delta_start: 0,
            length: 1,
            token_type: 0,
            token_modifiers_bitset: 0,
        };
        let mut data: Vec<u32> = (0..15).collect();
        let edits = vec![
            lsp_types::SemanticTokensEdit {
                start: 10,
                delete_count: 5,
                data: None,
            },
            lsp_types::SemanticTokensEdit {
                start: 0,
                delete_count: 0,
                data: Some(vec![tok(9)]),
            },
        ];
        apply_token_edits(&mut data, edits).unwrap();
        assert_eq!(data, [9, 0, 1, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        let before = data.clone();
        let out_of_range = vec![lsp_types::SemanticTokensEdit {
            start: 14,
            delete_count: 2,
            data: None,
        }];
        assert!(apply_token_edits(&mut data, out_of_range).is_err());
        let overlapping = vec![
            lsp_types::SemanticTokensEdit {
                start: 0,
                delete_count: 4,
                data: None,
            },
            lsp_types::SemanticTokensEdit {
                start: 2,
                delete_count: 1,
                data: None,
            },
        ];
        assert!(apply_token_edits(&mut data, overlapping).is_err());
        assert_eq!(data, before, "a refused delta leaves the set alone");
    }

    #[test]
    fn snippet_fields_are_linked_and_ordered_with_the_final_stop_last() {
        let e = expand_snippet_fields("for ${1:i} in ${2:0..n} { ${1}$0 }", &|_| None).unwrap();
        // `${1}` repeats the placeholder; `$0` stays after it.
        assert_eq!(e.text, "for i in 0..n { i }");
        assert_eq!(
            e.fields,
            vec![vec![4..5, 16..17], vec![9..13], vec![17..17]]
        );
        assert_eq!(e.caret, 17);
        // A mirror before its placeholder is filled too.
        let e = expand_snippet_fields("$1 = ${1:x}; ${2:y}", &|_| None).unwrap();
        assert_eq!(e.text, "x = x; y");
        assert_eq!(e.fields, vec![vec![0..1, 4..5], vec![7..8]]);
        let sel = |name: &str| (name == "TM_SELECTED_TEXT").then(|| "x + 1".to_owned());
        let e = expand_snippet_fields("(${TM_SELECTED_TEXT:default})$0", &sel).unwrap();
        assert_eq!(
            (e.text.as_str(), e.fields.clone()),
            ("(x + 1)", vec![vec![7..7]])
        );
        let e = expand_snippet_fields("${1|a,bb|}é$2", &|_| None).unwrap();
        assert_eq!(e.fields, vec![vec![0..1], vec![2..2]]);
    }
}
