//! Semantic editor features backed by language servers: completion, hover,
//! signature help, navigation, references, formatting, rename, code actions
//! and the workspace-wide problems list.
//!
//! Every request carries a [`RequestTicket`]; a superseded request of the
//! same kind is cancelled on the server, and an answer that no longer fits
//! the document (edited, closed, caret moved, server restarted, folder or
//! trust changed) is dropped. Edits from servers go through the shared
//! transaction engine: completion and formatting apply directly as one undo
//! step, rename and code actions are proposed for review.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_languages::lsp::lsp_types::{
    self, CodeAction, CodeActionOrCommand, CompletionItem, CompletionItemKind, CompletionTextEdit,
    Documentation, HoverContents, InsertTextFormat, MarkedString, ParameterLabel,
    PrepareRenameResponse, Uri,
};
use ide_languages::lsp::semantic::{
    CompletionTrigger, SemanticOp, SemanticRequest, SemanticResponse, expand_snippet_fields,
};
use ide_languages::lsp::uri_to_path;
use ide_languages::lsp::{RefreshKind, ServiceKey};
use ide_languages::refactoring::InnerAction;
use ide_text::{Selection, Utf16Position};

use super::transaction::{
    ChangeRange, ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange,
};
use super::{Ide, IdeEvent, Notice, SemanticStatus, to_utf16};
use crate::documents::{DocumentId, Severity};
use crate::search::fuzzy_score;
use crate::tickets::{Current, RequestTicket};

#[path = "navigation.rs"]
mod navigation;
pub use navigation::{ContextState, MAX_FANOUT_PROJECTS, MAX_FANOUT_SERVERS, SemanticContext};
#[path = "cross_language.rs"]
mod cross_language;
#[path = "hierarchy.rs"]
mod hierarchy;
#[path = "refactor_ops.rs"]
mod refactor_ops;
#[path = "semantic_readiness.rs"]
mod semantic_readiness;
pub use hierarchy::{
    Children, HierarchyNode, HierarchyTree, MAX_CHILDREN, MAX_IN_FLIGHT, MAX_NODES, TreeStatus,
};
pub use refactor_ops::RefactorAvailability;
#[path = "related.rs"]
pub(crate) mod related;
pub use related::tested_name;
#[path = "source_origin.rs"]
mod source_origin;
pub use source_origin::{SourceOrigin, dependency_kind};

/// Most completion entries shown after filtering.
pub const MAX_VISIBLE_COMPLETIONS: usize = 200;
/// Longest hover, signature or documentation text kept, in chars.
pub const MAX_DOC_CHARS: usize = 8_000;
/// Files and diagnostics per file kept for files that are not open.
pub const MAX_DIAGNOSTIC_FILES: usize = 1_000;
pub const MAX_DIAGNOSTICS_PER_FILE: usize = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    Plain,
    /// Resolve the selected completion item to show its details.
    ResolveView(usize),
    /// Resolve the item, then insert it.
    ResolveAccept(usize),
    /// Resolve the code action, then propose its edit.
    ResolveApply,
    /// Locations for an AI tool call: stored for the caller instead of
    /// navigating, and not bound to the caret.
    Tool(u64),
    /// The first step of a hierarchy: the item at the caret, then this.
    Hierarchy(Hierarchy),
    /// Resolve code lens `index` of the held lenses.
    Lens(usize),
    /// Format on save: apply the edits, then save (also when formatting
    /// fails or goes stale, so saving never depends on the server).
    SaveAfter,
    /// Code actions of one scope (refactorings, imports).
    Actions(ActionScope),
    /// A structural search or replace by the server (P4-019).
    Structural,
    /// A macro's expansion for a tab, not for a hover (P4E-057).
    Expansion,
    /// Rename the name at these characters; the answer must change it.
    Rename {
        start: usize,
        end: usize,
    },
}

/// Which code actions to ask for. Every scope is the server's own actions
/// (no edit is invented here); the scope only filters by kind and, for
/// whole-document scopes, picks the single matching action at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActionScope {
    /// Everything at the selection (quick fixes and the rest).
    All,
    /// Refactorings at the selection (extract, inline, rewrite such as
    /// change signature, move).
    Refactor,
    /// Extract variable, function, method, interface….
    Extract,
    /// Move an item (to another module or file).
    Move,
    /// Sort and clean the document's imports.
    OrganizeImports,
    /// Remove the document's unused imports.
    RemoveUnusedImports,
    /// Fix everything the server can fix in the document.
    FixAll,
    /// Every quick fix in the document the server marks as preferred (the
    /// LSP's mark for fixes safe to apply without choosing), with an edit
    /// and no server command, as one reviewed change (P4-016).
    SafeFixes,
    /// One operation of the refactoring catalogue (P4-014): the
    /// provider's table says which actions belong to it.
    Operation(ide_languages::refactoring::RefactorOp),
}

impl ActionScope {
    /// Kinds sent as `only` (prefixes: `refactor` covers `refactor.extract`).
    pub fn kinds(self) -> Option<&'static [&'static str]> {
        match self {
            Self::All => None,
            Self::Refactor => Some(&["refactor"]),
            Self::Extract => Some(&["refactor.extract"]),
            Self::Move => Some(&["refactor.move"]),
            Self::OrganizeImports => Some(&["source.organizeImports"]),
            // Servers offer this as a quick fix on unused-import
            // diagnostics or as an organize-imports variant.
            Self::RemoveUnusedImports => Some(&["quickfix", "source"]),
            Self::FixAll => Some(&["source.fixAll"]),
            Self::SafeFixes => Some(&["quickfix"]),
            // Asked with the provider's kinds (`Ide::operation_kinds`).
            Self::Operation(_) => None,
        }
    }

    /// Applies to the whole document, not the selection.
    pub fn whole_document(self) -> bool {
        match self {
            Self::OrganizeImports | Self::RemoveUnusedImports | Self::FixAll | Self::SafeFixes => {
                true
            }
            Self::Operation(op) => op.whole_document(),
            _ => false,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "code actions",
            Self::Refactor => "refactorings",
            Self::Extract => "extractions",
            Self::Move => "moves",
            Self::OrganizeImports => "import organization",
            Self::RemoveUnusedImports => "unused imports to remove",
            Self::FixAll => "fixes for the whole file",
            Self::SafeFixes => "safe fixes for the whole file",
            Self::Operation(op) => op.label(),
        }
    }

    /// Whether an action the server sent belongs to the scope.
    pub fn admits(self, action: &CodeActionOrCommand) -> bool {
        if let Self::Operation(_) = self {
            // Only the provider's table can say (`Ide::scope_admits`).
            return false;
        }
        let Some(kinds) = self.kinds() else {
            return true;
        };
        let CodeActionOrCommand::CodeAction(a) = action else {
            return false;
        };
        let kind = a.kind.as_ref().map(|k| k.as_str()).unwrap_or("");
        let kind_ok = kinds
            .iter()
            .any(|k| kind == *k || kind.starts_with(&format!("{k}.")));
        if self == Self::RemoveUnusedImports {
            let title = a.title.to_lowercase();
            return kind_ok && title.contains("unused") && title.contains("import");
        }
        if self == Self::SafeFixes {
            return kind_ok
                && a.is_preferred == Some(true)
                && a.edit.is_some()
                && a.command.is_none()
                && a.disabled.is_none();
        }
        kind_ok
    }
}

/// Lens commands the editor runs itself for any server. Every other
/// server command is shown but never run: servers do not get generic
/// command execution. Each takes `[uri, position, locations, ...]` (the
/// VS Code convention). Servers add their own through their provider
/// ([`ide_languages::provider::LanguageProvider::client_lens_commands`]);
/// the Java ones move to the Java provider with task 014.
pub const GENERIC_LENS_COMMANDS: &[&str] = &[
    "editor.action.showReferences",
    "editor.action.goToLocations",
    "editor.action.peekLocations",
    "java.show.references",
    "java.show.implementations",
];
/// Unresolved lenses resolved per revision (the rest show no title).
pub const MAX_LENS_RESOLVE: usize = 200;

/// One code lens: a title above a line; `runnable` when clicking it does
/// something (an allowlisted command).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LensItem {
    pub range: Range<usize>,
    pub title: Option<String>,
    pub runnable: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct HeldLenses {
    doc: DocumentId,
    revision: ide_text::Revision,
    items: Vec<LensItem>,
    raw: Vec<lsp_types::CodeLens>,
    resolved: usize,
}

/// Which hierarchy list to show for the symbol at the caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hierarchy {
    IncomingCalls,
    OutgoingCalls,
    Supertypes,
    Subtypes,
}

#[derive(Debug)]
struct Pending {
    ticket: RequestTicket,
    key: ServiceKey,
    purpose: Purpose,
    /// The ready epoch of the server when a refactoring plan was asked
    /// for ([`crate::semantic_readiness`]); `None` when not checked.
    readiness: Option<u64>,
    /// The ready epoch when it was asked, whatever it was asked for;
    /// `None` while the server was loading.
    asked: Option<u64>,
    request: SemanticRequest,
    since: Instant,
    /// The notification that says it is still running.
    notified: Option<crate::notifications::NotificationId>,
}

/// After this a search that still runs is shown, with a way to stop it.
const SHOW_SEARCH_AFTER: std::time::Duration = std::time::Duration::from_secs(10);

/// Where the completion list was asked for, to keep using it while the
/// user types more of the same word.
#[derive(Debug)]
struct CompletionSession {
    doc: DocumentId,
    /// The language service; `None` for proposals the core makes itself
    /// (structured files with a schema).
    key: Option<ServiceKey>,
    /// Start of the word being completed (char offset).
    anchor: usize,
    /// Caret when the request was sent; server ranges end here.
    request_caret: usize,
    request_revision: ide_text::Revision,
    line: usize,
    /// The line's text before `anchor`, which must not change.
    line_prefix: String,
    items: Vec<CompletionItem>,
    resolved: Vec<bool>,
    is_incomplete: bool,
    loading: bool,
    /// Indexes into `items`, best first.
    filtered: Vec<usize>,
    selected: usize,
}

/// Templates offered as completion items at once.
const MAX_TEMPLATE_COMPLETIONS: usize = 64;

/// The template a fast-path completion item stands for.
fn template_index(item: &CompletionItem) -> Option<usize> {
    item.data
        .as_ref()?
        .get("soriteTemplate")?
        .as_u64()
        .map(|i| i as usize)
}

fn is_template_item(item: &CompletionItem) -> bool {
    template_index(item).is_some()
}

/// A completion entry as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionEntry {
    pub label: String,
    pub kind: Option<&'static str>,
    pub detail: Option<String>,
    pub documentation: Option<String>,
    pub deprecated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionView {
    pub doc: DocumentId,
    /// Start of the completed word; the popup is placed under it.
    pub anchor: usize,
    pub entries: Vec<CompletionEntry>,
    pub selected: usize,
    pub loading: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoverInfo {
    pub doc: DocumentId,
    /// The char offset the hover was asked for.
    pub offset: usize,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineEntry {
    pub name: String,
    pub detail: Option<String>,
    /// LSP symbol kind number (1 = file ... 26 = type parameter).
    pub kind: u32,
    /// Char range of the whole symbol.
    pub range: Range<usize>,
    /// Char range of its name.
    pub selection: Range<usize>,
    pub depth: usize,
}

/// The outline of one document at one revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outline {
    pub doc: DocumentId,
    pub revision: ide_text::Revision,
    pub entries: Vec<OutlineEntry>,
    /// The server answered more than the bounds allow.
    pub truncated: bool,
}

/// Occurrences of the symbol under the caret, for one document revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrences {
    pub doc: DocumentId,
    pub revision: ide_text::Revision,
    pub offset: usize,
    /// Char ranges, with whether each is a write.
    pub ranges: Vec<(Range<usize>, bool)>,
}

/// The tab stops of a snippet just inserted by a completion, as char
/// ranges of the document at `revision` in visiting order (each stop is
/// every place it appears; the last is where the caret leaves the
/// snippet). The editor maps them through later edits and moves between
/// them with Tab and Shift+Tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetFields {
    pub doc: DocumentId,
    pub revision: ide_text::Revision,
    pub fields: Vec<Vec<Range<usize>>>,
}

/// The server's folding ranges for one document revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folds {
    pub doc: DocumentId,
    pub revision: ide_text::Revision,
    pub folds: Vec<ide_languages::lsp::semantic::Fold>,
}

/// Semantic tokens of one document revision, in the server's relative
/// encoding (five numbers per token: line delta, start delta in UTF-16,
/// length in UTF-16, type, modifiers) with the legend naming them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticTokens {
    pub doc: DocumentId,
    pub revision: ide_text::Revision,
    /// The service generation that produced them (a delta needs the same).
    pub generation: u64,
    pub result_id: Option<String>,
    pub data: Vec<u32>,
    pub types: Vec<String>,
    pub modifiers: Vec<String>,
}

/// One inlay hint at a char offset.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InlayHint {
    pub offset: usize,
    pub label: String,
    pub kind: Option<String>,
    pub pad_left: bool,
    pub pad_right: bool,
}

/// Inlay hints for a char range of one document revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlayHints {
    pub doc: DocumentId,
    pub revision: ide_text::Revision,
    pub range: Range<usize>,
    pub hints: Vec<InlayHint>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureInfo {
    pub doc: DocumentId,
    pub label: String,
    /// The active parameter within `label`, in chars.
    pub active: Option<Range<usize>>,
    pub documentation: Option<String>,
    /// e.g. "1/2" when there are overloads.
    pub overloads: Option<String>,
}

/// How a navigation result was found (P4-011). Every result carries one,
/// and frontends show it: an exact result comes from a language server
/// that resolved the symbol, an approximate one from syntax (the symbol
/// index, structured formats), a textual one from matching the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum ResultClass {
    #[default]
    Exact,
    Approximate,
    Textual,
}

impl ResultClass {
    pub fn label(self) -> &'static str {
        match self {
            ResultClass::Exact => "exact",
            ResultClass::Approximate => "approximate",
            ResultClass::Textual => "textual",
        }
    }
}

/// Whether a usage reads or writes the symbol, where the provider says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Access {
    Read,
    Write,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocationItem {
    pub path: PathBuf,
    /// Zero-based line and UTF-16 column.
    pub position: Utf16Position,
    /// The line's text, for open documents.
    pub preview: Option<String>,
    pub class: ResultClass,
    /// The project the file belongs to (its display name), for grouping.
    pub project: Option<String>,
    pub access: Option<Access>,
    /// A cross-language result (P4-015): the relation that links it, its
    /// evidence and whether it is ambiguous, in words. Frontends keep these
    /// apart from same-language results.
    pub relation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocationList {
    pub title: String,
    /// References (shown in a panel) rather than definitions (a picker).
    pub references: bool,
    pub items: Vec<LocationItem>,
    /// Parts of the answer that are missing or still coming: a project
    /// whose server is not running, still starting or failed.
    pub partial: Vec<String>,
    /// Projects whose selected configuration, target or environment the
    /// answering server does not apply (results follow its default).
    pub context: Vec<String>,
    /// Answers still expected (results stream in as they arrive).
    pub searching: usize,
    /// The query a streaming list answers (it keeps this while answers
    /// arrive); 0 for a list that comes whole.
    pub query: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeActionItem {
    pub title: String,
    pub kind: Option<String>,
    pub preferred: bool,
    /// Why it cannot be chosen.
    pub disabled: Option<String>,
    /// Choosing it lists the actions inside it.
    pub opens: bool,
}

#[derive(Debug, Clone)]
struct CodeActionMenu {
    doc: DocumentId,
    key: ServiceKey,
    actions: Vec<CodeActionOrCommand>,
    /// The group the person opened: its title and the actions inside,
    /// shown instead of `actions`.
    group: Option<(String, Vec<InnerAction>)>,
}

const NOT_RUN: &str = "runs a server command, which Sorite does not do";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameTarget {
    pub doc: DocumentId,
    pub range: Range<usize>,
    pub placeholder: String,
}

/// One problem, wherever it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub severity: Severity,
    pub message: String,
    pub source: Option<String>,
    pub code: Option<String>,
    /// Zero-based line and UTF-16 column.
    pub position: Utf16Position,
    /// How sure the tool is, from its language module's description;
    /// `None` when no module describes the tool (P4-016).
    pub certainty: Option<ide_languages::inspections::Certainty>,
    /// Why an unused-code finding is not confirmed: the file uses
    /// reflection, conditional compilation or another construct the tool
    /// cannot see through (P4-017).
    pub caveat: Option<&'static str>,
}

impl Problem {
    /// The stable rule id: `source/code`, else the code or the source.
    pub fn rule_id(&self) -> Option<String> {
        crate::inspections::rule_names(self.source.as_deref(), self.code.as_deref())
            .into_iter()
            .next()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProblemFile {
    pub path: PathBuf,
    pub open: Option<DocumentId>,
    pub problems: Vec<Problem>,
}

#[derive(Debug, Default)]
struct StoredFile {
    server: String,
    version: Option<i32>,
    diagnostics: Vec<lsp_types::Diagnostic>,
}

/// The latest diagnostics a server published for each file, open or not.
/// Bounded: files beyond the limit are counted, not stored.
#[derive(Debug, Default)]
pub(crate) struct DiagnosticStore {
    files: HashMap<PathBuf, StoredFile>,
    pub(crate) dropped_files: usize,
}

/// `diagnostics` without those that say the same about the same place. A
/// server that checks a file once per target (a crate's library and its
/// tests) reports each finding of the shared code for both.
pub(crate) fn without_repeats(
    mut diagnostics: Vec<lsp_types::Diagnostic>,
) -> Vec<lsp_types::Diagnostic> {
    let mut seen = std::collections::HashSet::new();
    diagnostics.retain(|d| {
        let (start, end) = (d.range.start, d.range.end);
        seen.insert((
            (start.line, start.character, end.line, end.character),
            d.source.clone(),
            d.code.as_ref().map(super::code_text),
            d.message.clone(),
        ))
    });
    diagnostics
}

impl DiagnosticStore {
    /// Whether any file has stored problems.
    pub(crate) fn has_files(&self) -> bool {
        !self.files.is_empty()
    }

    fn publish(
        &mut self,
        server: &str,
        path: PathBuf,
        version: Option<i32>,
        mut diagnostics: Vec<lsp_types::Diagnostic>,
    ) {
        if diagnostics.is_empty() {
            self.files.remove(&path);
            return;
        }
        if !self.files.contains_key(&path) && self.files.len() >= MAX_DIAGNOSTIC_FILES {
            self.dropped_files += 1;
            return;
        }
        diagnostics.truncate(MAX_DIAGNOSTICS_PER_FILE);
        self.files.insert(
            path,
            StoredFile {
                server: server.to_owned(),
                version,
                diagnostics,
            },
        );
    }

    /// What `server` last reported about `path`, with the text version.
    pub(crate) fn stored(
        &self,
        server: &str,
        path: &Path,
    ) -> Option<(Option<i32>, Vec<lsp_types::Diagnostic>)> {
        self.files
            .get(path)
            .filter(|f| f.server == server)
            .map(|f| (f.version, f.diagnostics.clone()))
    }

    fn clear_server(&mut self, server: &str) {
        self.files.retain(|_, f| f.server != server);
    }
}

/// How often a server asked for each kind of result to be fetched again,
/// for one document ([`Ide::semantic_refreshes`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SemanticRefreshes {
    pub tokens: u64,
    pub hints: u64,
    pub lenses: u64,
    /// The person chose who answers the outline, folding and symbol
    /// highlights anew; servers do not ask for these.
    pub owners: u64,
}

#[derive(Debug, Default)]
pub(crate) struct SemanticState {
    pending: HashMap<SemanticOp, Pending>,
    completion: Option<CompletionSession>,
    /// Automatic completion waiting for a typing pause.
    completion_due: Option<(DocumentId, Instant, CompletionTrigger)>,
    hover: Option<HoverInfo>,
    signature: Option<SignatureInfo>,
    pub(crate) locations: Option<LocationList>,
    code_actions: Option<CodeActionMenu>,
    pub(crate) rename: Option<RenameTarget>,
    outline: Option<Outline>,
    occurrences: Option<Occurrences>,
    folds: Option<Folds>,
    hints: Option<InlayHints>,
    /// The char range of the inlay-hint request in flight.
    hints_asked: Option<Range<usize>>,
    lenses: Option<HeldLenses>,
    snippet: Option<SnippetFields>,
    /// The last semantic tokens (kept after edits as the base of a delta).
    tokens: Option<SemanticTokens>,
    /// Counts full and delta requests sent (diagnostics and tests).
    pub(crate) token_requests: (u64, u64),
    pub(crate) diagnostics: DiagnosticStore,
    /// Finished locations requests made for AI tool calls, by call.
    tool_locations: HashMap<u64, Result<Vec<LocationItem>, String>>,
    /// Documents that held semantic state at the last
    /// [`Ide::semantics_touched`], so a popup that closes still invalidates
    /// the document it was shown on.
    shown: Vec<DocumentId>,
    /// Set where semantic state may change; turned into marks by
    /// [`Ide::flush_semantics`] before invalidations are drained.
    touched: bool,
    /// Per open document: how many `workspace/*/refresh` requests of its
    /// server dropped held results ([`Ide::semantic_refreshes`]). Only
    /// grows while the document is open.
    refreshes: HashMap<DocumentId, SemanticRefreshes>,
    /// A usages or implementations query also asked of the servers of
    /// dependent projects (P4-011).
    fanout: Option<navigation::Fanout>,
    /// The open hierarchy tree (P4-012).
    hierarchy: Option<hierarchy::HierarchyState>,
    /// Source/test navigation and related-symbol lookups (P4-012).
    related: related::RelatedState,
    /// File moves and allowlisted commands of refactorings (P4-014).
    refactor: refactor_ops::RefactorState,
    relations: cross_language::RelationsState,
    /// Folder inspection profiles, read lazily (P4-016).
    pub(crate) folder_profiles: crate::session::inspection_registry::FolderProfiles,
    /// Explicit workspace-wide analysis runs (P4-016).
    pub(crate) analysis_runs: crate::session::workspace_analysis::AnalysisState,
    /// Unused-code trust and the unreferenced-declaration scan (P4-017).
    pub(crate) unused: crate::session::unused_code::UnusedState,
    /// The latest change-impact analysis (P4-030).
    pub(crate) impact: crate::session::change_impact::ImpactStore,
    /// Boundary rules and their latest check (P4-031).
    pub(crate) architecture: crate::session::architecture::ArchitectureState,
    /// History at the point of use (P4-032).
    pub(crate) history_context: crate::session::history_context::HistoryContextStore,
    /// Structural search and its server requests (P4-019).
    pub(crate) structural: crate::session::structural_search::StructuralSearchState,
    /// The words left for later in the folder's comments (P4E-035).
    pub(crate) markers: crate::session::markers::MarkerState,
    /// Template sets from the configuration folder, read the first time a
    /// template is asked for (P4-023).
    pub(crate) template_sets: std::sync::OnceLock<crate::templates::TemplateSets>,
    /// Expand and Shrink Selection (P4-023).
    pub(crate) selection_steps: crate::session::structural_selection::SelectionSteps,
    /// Framework facts of one project (P4-020).
    pub(crate) frameworks: crate::session::frameworks::FrameworkState,
    /// Query facts of one document (ADR 0108 stage 2).
    pub(crate) queries: crate::session::queries::QueryState,
}

/// Results that depend on where the caret is.
pub(crate) fn caret_bound(op: SemanticOp) -> bool {
    matches!(
        op,
        SemanticOp::Definition
            | SemanticOp::Implementation
            | SemanticOp::PrepareCallHierarchy
            | SemanticOp::PrepareTypeHierarchy
            | SemanticOp::Completion
            | SemanticOp::SignatureHelp
            | SemanticOp::CodeActions
            | SemanticOp::PrepareRename
            | SemanticOp::ExpandMacro
    )
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn truncate(mut text: String) -> String {
    if let Some((byte, _)) = text.char_indices().nth(MAX_DOC_CHARS) {
        text.truncate(byte);
        text.push('…');
    }
    text
}

/// Markdown or marked strings as readable plain text: code fences are
/// dropped (their content kept), emphasis and inline-code markers removed.
pub fn markdown_to_text(markdown: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_fence = false;
    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            // Code is kept as written: no markup, no blank-line folding.
            out.push(line.to_owned());
            continue;
        }
        // A thematic break (`---`, `***`, `___`) separates sections; plain
        // text shows it as a blank line rather than literal punctuation.
        let text = if is_thematic_break(trimmed) {
            String::new()
        } else {
            line.replace("**", "").replace('`', "")
        };
        if text.trim().is_empty() && out.last().is_some_and(|l| l.trim().is_empty()) {
            continue;
        }
        out.push(text);
    }
    truncate(out.join("\n").trim().to_owned())
}

fn is_thematic_break(line: &str) -> bool {
    let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    compact.len() >= 3
        && ['-', '*', '_']
            .iter()
            .any(|&mark| compact.chars().all(|c| c == mark))
}

fn documentation_text(doc: &Option<Documentation>) -> Option<String> {
    match doc.as_ref()? {
        Documentation::String(s) => Some(truncate(s.clone())),
        Documentation::MarkupContent(m) => Some(markdown_to_text(&m.value)),
    }
    .filter(|s| !s.is_empty())
}

fn hover_text(contents: HoverContents) -> String {
    let marked = |m: MarkedString| match m {
        MarkedString::String(s) => s,
        MarkedString::LanguageString(l) => l.value,
    };
    match contents {
        HoverContents::Scalar(m) => markdown_to_text(&marked(m)),
        HoverContents::Array(list) => markdown_to_text(
            &list
                .into_iter()
                .map(marked)
                .collect::<Vec<_>>()
                .join("\n\n"),
        ),
        HoverContents::Markup(m) => markdown_to_text(&m.value),
    }
}

fn kind_label(kind: Option<CompletionItemKind>) -> Option<&'static str> {
    let kind = kind?;
    Some(match kind {
        CompletionItemKind::METHOD => "method",
        CompletionItemKind::FUNCTION => "function",
        CompletionItemKind::CONSTRUCTOR => "constructor",
        CompletionItemKind::FIELD => "field",
        CompletionItemKind::VARIABLE => "variable",
        CompletionItemKind::CLASS => "class",
        CompletionItemKind::INTERFACE => "interface",
        CompletionItemKind::MODULE => "module",
        CompletionItemKind::PROPERTY => "property",
        CompletionItemKind::ENUM => "enum",
        CompletionItemKind::KEYWORD => "keyword",
        CompletionItemKind::SNIPPET => "snippet",
        CompletionItemKind::CONSTANT => "constant",
        CompletionItemKind::STRUCT => "struct",
        CompletionItemKind::ENUM_MEMBER => "variant",
        CompletionItemKind::TYPE_PARAMETER => "type parameter",
        CompletionItemKind::FILE => "file",
        CompletionItemKind::FOLDER => "folder",
        _ => "item",
    })
}

/// Queries the editor makes on its own (as the text or caret changes),
/// as opposed to requests the person asked for.
fn background_query(op: SemanticOp) -> bool {
    matches!(
        op,
        SemanticOp::Completion
            | SemanticOp::CompletionResolve
            | SemanticOp::Hover
            | SemanticOp::SignatureHelp
            | SemanticOp::DocumentSymbols
            | SemanticOp::DocumentHighlight
            | SemanticOp::FoldingRanges
            | SemanticOp::InlayHints
            | SemanticOp::SemanticTokens
            | SemanticOp::SemanticTokensDelta
            | SemanticOp::CodeLens
            | SemanticOp::CodeLensResolve
    )
}

impl Ide {
    // ---- plumbing -------------------------------------------------------------

    /// The service and URI for a semantic request on `id`, or a message
    /// saying why there is none.
    pub(crate) fn semantic_target(
        &self,
        id: DocumentId,
        op: SemanticOp,
    ) -> Result<(ServiceKey, Uri), String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        let what = op.label();
        if let Some(why) = self.server_not_asked(id, op) {
            return Err(why);
        }
        let (Some(key), Some(uri)) = (doc.service.clone(), doc.uri.clone()) else {
            return Err(match self.language_status(id).semantic {
                SemanticStatus::RestrictedWorkspace { server } => {
                    format!("{what} needs {server}, which is disabled in restricted workspaces")
                }
                SemanticStatus::NoServer => {
                    format!("No language server provides {what} for this file")
                }
                SemanticStatus::DisabledByProfile { server } => {
                    format!("{server} is disabled by the current profile")
                }
                SemanticStatus::OutsideWorkspace => "File is outside the workspace".into(),
                SemanticStatus::LargeDocument { server } => format!(
                    "{what} is off in large files: {server} is not given files over {} MiB or {} lines",
                    ide_text::LARGE_DOCUMENT_BYTES / (1024 * 1024),
                    ide_text::LARGE_DOCUMENT_LINES
                ),
                SemanticStatus::Service { .. } => "Language server is not available".into(),
            });
        };
        // While the server starts (first use, or again after an idle
        // unload) its capabilities are unknown: the manager holds a request
        // the person asked for and answers it, or says it is unsupported,
        // once ready. Background queries are asked again when it is ready.
        let starting = !background_query(op)
            && matches!(
                self.services.state(&key),
                Some(ide_languages::lsp::ServiceState::Starting)
            );
        if !starting && !self.services.supports(&key, op) {
            return Err(format!("{} does not support {what}", key.server_id));
        }
        Ok((key, uri))
    }

    /// Send `request` for `id`, replacing an outstanding request of the
    /// same kind.
    pub(crate) fn send_semantic(
        &mut self,
        id: DocumentId,
        request: SemanticRequest,
        purpose: Purpose,
    ) -> Result<(), String> {
        self.semantic.touched = true;
        let op = request.op();
        let (key, uri) = self.semantic_target(id, op)?;
        let readiness = self.plan_readiness(&key, op, purpose)?;
        if op.is_search()
            && let Some(running) = self.semantic.pending.get(&op)
        {
            let persons = !matches!(running.purpose, Purpose::Tool(_));
            if persons && matches!(purpose, Purpose::Tool(_)) {
                return Err(format!(
                    "{} is running for the person; ask again when it has ended",
                    op.label()
                ));
            }
        }
        self.cancel_semantic(op);
        let doc = &self.documents[&id];
        let (revision, caret) = (doc.revision(), doc.selection.head);
        self.next_tag += 1;
        let tag = self.next_tag;
        let generation = self
            .services
            .request(&key, &uri, &request, tag)
            .map_err(|err| err.to_string())?;
        let asked = self.ready_epoch(&key);
        let ticket = RequestTicket {
            id: tag,
            epoch: self.permission_epoch,
            document: id,
            revision,
            generation,
            kind: op,
            caret: (caret_bound(op) && !matches!(purpose, Purpose::Tool(_))).then_some(caret),
        };
        self.semantic.pending.insert(
            op,
            Pending {
                ticket,
                key,
                purpose,
                readiness,
                asked,
                request,
                since: Instant::now(),
                notified: None,
            },
        );
        Ok(())
    }

    /// Whether exactly this search already runs for the person. Asking for
    /// it again waits for the same answer: cancelling it would throw away
    /// what the server has done so far.
    fn search_runs(&self, id: DocumentId, request: &SemanticRequest) -> bool {
        let (Some(doc), Some(p)) = (
            self.documents.get(&id),
            self.semantic.pending.get(&request.op()),
        ) else {
            return false;
        };
        request.op().is_search()
            && p.purpose == Purpose::Plain
            && p.request == *request
            && p.ticket.document == id
            && p.ticket.revision == doc.revision()
            && p.ticket.epoch == self.permission_epoch
            && doc.service.as_ref() == Some(&p.key)
    }

    /// Say that a search still runs, once it has taken a while.
    fn show_long_searches(&mut self, now: Instant) {
        use crate::notifications as n;
        let long: Vec<SemanticOp> = (self.semantic.pending.iter())
            .filter(|(op, p)| {
                op.is_search()
                    && !matches!(p.purpose, Purpose::Tool(_))
                    && p.notified.is_none()
                    && now.duration_since(p.since) >= SHOW_SEARCH_AFTER
            })
            .map(|(op, _)| *op)
            .collect();
        for op in long {
            let server = self.semantic.pending[&op].key.server_id.clone();
            let mut spec = n::NotificationSpec::new(
                n::NotificationLevel::Info,
                n::NotificationSource::Subsystem("language"),
                format!("Still running: {}", op.label()),
                format!("{server} is reading the whole project. The first search is the slowest."),
            );
            spec.progress = Some(n::NotificationProgress {
                cancellable: true,
                ..Default::default()
            });
            spec.awaited = true;
            let id = self.notify_operation(spec, Some(n::Operation::Search(op)));
            if let Some(p) = self.semantic.pending.get_mut(&op) {
                p.notified = Some(id);
            }
        }
    }

    /// The notification of a search ends with the search.
    fn search_ended(&mut self, pending: &Pending) {
        if let Some(id) = pending.notified {
            let level = crate::notifications::NotificationLevel::Info;
            self.finish_notification(id, level, "Ended");
        }
    }

    pub(crate) fn semantic_pending(&self, op: SemanticOp) -> bool {
        self.semantic.pending.contains_key(&op)
    }

    pub(crate) fn cancel_queries(&mut self) {
        self.cancel_semantic(SemanticOp::QueryFacts);
    }

    pub(crate) fn cancel_semantic(&mut self, op: SemanticOp) {
        self.semantic.touched = true;
        self.cancel_fanout(op);
        if let Some(pending) = self.semantic.pending.remove(&op) {
            self.search_ended(&pending);
            self.services.cancel(&pending.key, pending.ticket.id);
            if let Purpose::Tool(call) = pending.purpose {
                self.semantic.tool_locations.insert(
                    call,
                    Err("cancelled: the request was replaced or became stale".into()),
                );
            }
        }
    }

    /// Cancel everything outstanding and close every popup (folder, trust
    /// or server changes).
    pub(crate) fn reset_semantics(&mut self) {
        self.close_hierarchy();
        self.clear_workspace_symbols();
        let ops: Vec<SemanticOp> = self.semantic.pending.keys().copied().collect();
        for op in ops {
            self.cancel_semantic(op);
        }
        let diagnostics = std::mem::take(&mut self.semantic.diagnostics);
        let tool_locations = std::mem::take(&mut self.semantic.tool_locations);
        let shown = std::mem::take(&mut self.semantic.shown);
        let refreshes = std::mem::take(&mut self.semantic.refreshes);
        self.semantic = super::SemanticState {
            diagnostics,
            tool_locations,
            shown,
            refreshes,
            ..Default::default()
        };
        self.semantics_touched();
    }

    /// A server asked for results of `kind` to be fetched again
    /// (`workspace/{semanticTokens,inlayHint,codeLens}/refresh`): drop what
    /// is held or in flight of that kind for the documents it serves, count
    /// a refresh for each and mark them, so frontends ask again once.
    /// Diagnostics are pushed by servers here, so a diagnostics refresh
    /// needs nothing.
    pub(crate) fn semantic_refresh(&mut self, key: &ServiceKey, kind: RefreshKind) {
        let ops: &[SemanticOp] = match kind {
            RefreshKind::InlayHints => &[SemanticOp::InlayHints],
            RefreshKind::CodeLenses => &[SemanticOp::CodeLens, SemanticOp::CodeLensResolve],
            RefreshKind::SemanticTokens => {
                &[SemanticOp::SemanticTokens, SemanticOp::SemanticTokensDelta]
            }
            RefreshKind::Diagnostics => return,
        };
        let docs: Vec<DocumentId> = self
            .documents
            .iter()
            .filter(|(_, d)| d.service.as_ref() == Some(key))
            .map(|(id, _)| *id)
            .collect();
        if docs.is_empty() {
            return;
        }
        for op in ops {
            if self
                .semantic
                .pending
                .get(op)
                .is_some_and(|p| docs.contains(&p.ticket.document))
            {
                self.cancel_semantic(*op);
            }
        }
        let s = &mut self.semantic;
        match kind {
            RefreshKind::InlayHints => {
                if s.hints.as_ref().is_some_and(|h| docs.contains(&h.doc)) {
                    s.hints = None;
                }
                s.hints_asked = None;
            }
            RefreshKind::CodeLenses => {
                if s.lenses.as_ref().is_some_and(|l| docs.contains(&l.doc)) {
                    s.lenses = None;
                }
            }
            RefreshKind::SemanticTokens => {
                if s.tokens.as_ref().is_some_and(|t| docs.contains(&t.doc)) {
                    s.tokens = None;
                }
            }
            RefreshKind::Diagnostics => {}
        }
        for id in docs {
            let counts = self.semantic.refreshes.entry(id).or_default();
            match kind {
                RefreshKind::InlayHints => counts.hints += 1,
                RefreshKind::CodeLenses => counts.lenses += 1,
                RefreshKind::SemanticTokens => counts.tokens += 1,
                RefreshKind::Diagnostics => {}
            }
            self.mark(crate::invalidations::Invalidation::Semantics {
                doc: crate::invalidations::document(id),
            });
        }
        self.semantic.touched = true;
    }

    /// The person changed who answers (`[language.<id>.features]`): drop
    /// what is held or in flight of every kind that can be chosen, for
    /// every open document, and count a refresh for each.
    pub(crate) fn semantic_owners_changed(&mut self) {
        let ops: Vec<SemanticOp> = self
            .semantic
            .pending
            .keys()
            .copied()
            .filter(|op| super::feature_owners::LanguageFeature::of(*op).is_some())
            .collect();
        for op in ops {
            self.cancel_semantic(op);
        }
        let s = &mut self.semantic;
        s.outline = None;
        s.folds = None;
        s.occurrences = None;
        s.hints = None;
        s.hints_asked = None;
        s.lenses = None;
        s.tokens = None;
        s.touched = true;
        let ids: Vec<DocumentId> = self.documents.keys().copied().collect();
        for id in ids {
            let counts = self.semantic.refreshes.entry(id).or_default();
            counts.tokens += 1;
            counts.hints += 1;
            counts.lenses += 1;
            counts.owners += 1;
            self.mark(crate::invalidations::Invalidation::Semantics {
                doc: crate::invalidations::document(id),
            });
        }
    }

    /// How many server refresh requests have dropped results held for
    /// `id` since it opened, by kind. A frontend that remembers asking for
    /// a revision asks for a kind again, once, when that kind's count
    /// moves; the other kinds may still be in flight and are left alone.
    pub fn semantic_refreshes(&self, id: DocumentId) -> SemanticRefreshes {
        self.semantic
            .refreshes
            .get(&id)
            .copied()
            .unwrap_or_default()
    }

    /// The documents that hold semantic state (popups, outline, folds,
    /// hints, tokens, lenses, snippet fields), current or not.
    fn semantic_documents(&self) -> Vec<DocumentId> {
        let s = &self.semantic;
        let held = [
            s.completion.as_ref().map(|c| c.doc),
            s.hover.as_ref().map(|h| h.doc),
            s.signature.as_ref().map(|x| x.doc),
            s.code_actions.as_ref().map(|m| m.doc),
            s.outline.as_ref().map(|o| o.doc),
            s.occurrences.as_ref().map(|o| o.doc),
            s.folds.as_ref().map(|f| f.doc),
            s.hints.as_ref().map(|h| h.doc),
            s.tokens.as_ref().map(|t| t.doc),
            s.lenses.as_ref().map(|l| l.doc),
            s.snippet.as_ref().map(|f| f.doc),
        ];
        let mut docs = Vec::new();
        for id in held.into_iter().flatten() {
            if !docs.contains(&id) {
                docs.push(id);
            }
        }
        docs
    }

    /// Semantic state changed: invalidate every document that holds some
    /// now or held some at the last call (a closed popup). Marks only say
    /// "pull again", so over-marking a document that is unchanged is safe;
    /// the set is at most a dozen documents.
    pub(crate) fn flush_semantics(&mut self) {
        if std::mem::take(&mut self.semantic.touched) {
            self.semantics_touched();
        }
    }

    pub(crate) fn semantics_touched(&mut self) {
        let now = self.semantic_documents();
        let before = std::mem::replace(&mut self.semantic.shown, now.clone());
        for id in before.into_iter().chain(now) {
            self.mark(crate::invalidations::Invalidation::Semantics {
                doc: crate::invalidations::document(id),
            });
        }
    }

    /// A held document's text changed: its semantic state (offsets,
    /// revision) is pulled again.
    /// On the typing path: only sets a flag, without allocating.
    pub(crate) fn semantics_text_changed(&mut self, id: DocumentId) {
        let s = &self.semantic;
        let held = s.shown.contains(&id)
            || s.completion.as_ref().is_some_and(|c| c.doc == id)
            || s.hover.as_ref().is_some_and(|h| h.doc == id)
            || s.signature.as_ref().is_some_and(|x| x.doc == id)
            || s.code_actions.as_ref().is_some_and(|m| m.doc == id)
            || s.outline.as_ref().is_some_and(|o| o.doc == id)
            || s.occurrences.as_ref().is_some_and(|o| o.doc == id)
            || s.folds.as_ref().is_some_and(|f| f.doc == id)
            || s.hints.as_ref().is_some_and(|h| h.doc == id)
            || s.tokens.as_ref().is_some_and(|t| t.doc == id)
            || s.lenses.as_ref().is_some_and(|l| l.doc == id)
            || s.snippet.as_ref().is_some_and(|f| f.doc == id);
        if held {
            self.semantic.touched = true;
        }
    }

    /// A document changed or closed: requests about it are stale.
    pub(crate) fn semantics_document_changed(&mut self, id: DocumentId, closed: bool) {
        let stale: Vec<SemanticOp> = self
            .semantic
            .pending
            .iter()
            .filter(|(op, p)| {
                // A list of references is still of use after an edit, and
                // says that it is from before.
                let kept = !closed && **op == SemanticOp::References && p.purpose == Purpose::Plain;
                p.ticket.document == id
                    && !kept
                    && !matches!(op, SemanticOp::Completion | SemanticOp::CompletionResolve)
            })
            .map(|(op, _)| *op)
            .collect();
        for op in stale {
            self.cancel_semantic(op);
        }
        if self.semantic.hover.as_ref().is_some_and(|h| h.doc == id) {
            self.semantic.hover = None;
        }
        if self
            .semantic
            .code_actions
            .as_ref()
            .is_some_and(|m| m.doc == id)
        {
            self.semantic.code_actions = None;
        }
        if self.semantic.rename.as_ref().is_some_and(|r| r.doc == id) {
            self.semantic.rename = None;
        }
        if closed {
            self.semantic.refreshes.remove(&id);
            if self
                .semantic
                .completion
                .as_ref()
                .is_some_and(|c| c.doc == id)
            {
                self.completion_close();
            }
            if self
                .semantic
                .signature
                .as_ref()
                .is_some_and(|s| s.doc == id)
            {
                self.semantic.signature = None;
            }
        }
        self.semantics_text_changed(id);
    }

    /// The caret moved (not by typing): caret-bound results are stale and
    /// the completion and signature popups close.
    pub(crate) fn semantics_caret_moved(&mut self, id: DocumentId) {
        self.semantic.touched = true;
        let stale: Vec<SemanticOp> = self
            .semantic
            .pending
            .iter()
            .filter(|(op, p)| p.ticket.document == id && caret_bound(**op))
            .map(|(op, _)| *op)
            .collect();
        for op in stale {
            self.cancel_semantic(op);
        }
        if self
            .semantic
            .completion
            .as_ref()
            .is_some_and(|c| c.doc == id)
        {
            self.completion_close();
        }
        if self
            .semantic
            .signature
            .as_ref()
            .is_some_and(|s| s.doc == id)
        {
            self.semantic.signature = None;
        }
    }

    /// When automatic completion is due, for scheduling a wakeup.
    pub(crate) fn semantics_deadline(&self) -> Option<Instant> {
        let completion = self.semantic.completion_due.as_ref().map(|(_, at, _)| *at);
        // A cross-language group waiting for its References list looks
        // again shortly (bounded: it is dropped after a minute).
        let parked = self
            .relations_waiting()
            .then(|| Instant::now() + std::time::Duration::from_millis(50));
        let search = (self.semantic.pending.iter())
            .filter(|(op, p)| {
                op.is_search() && p.notified.is_none() && !matches!(p.purpose, Purpose::Tool(_))
            })
            .map(|(_, p)| p.since + SHOW_SEARCH_AFTER)
            .min();
        [completion, parked, search].into_iter().flatten().min()
    }

    pub(crate) fn semantics_tick(&mut self, now: Instant, events: &mut Vec<IdeEvent>) {
        self.related_tick(events);
        self.relations_tick(events);
        self.refactor_tick(now);
        self.file_move_relations_tick(events);
        self.show_long_searches(now);
        if let Some((id, at, _)) = &self.semantic.completion_due
            && now >= *at
        {
            let id = *id;
            let (_, _, trigger) = self.semantic.completion_due.take().expect("checked");
            if let Err(err) = self.request_completion(id, trigger) {
                log::debug!("automatic completion not requested: {err}");
            }
        }
    }

    /// Store published diagnostics for the problems list (open or not).
    pub(crate) fn store_diagnostics(
        &mut self,
        key: &ServiceKey,
        uri: &Uri,
        version: Option<i32>,
        diagnostics: &[lsp_types::Diagnostic],
    ) {
        // Only from a service some open document still uses.
        if !self
            .documents
            .values()
            .any(|d| d.service.as_ref() == Some(key))
        {
            return;
        }
        let Some(path) = uri_to_path(uri) else {
            return;
        };
        if self.owner_root(&path).is_none() {
            return; // outside the folder: not this workspace's problem list
        }
        self.semantic
            .diagnostics
            .publish(&key.server_id, path, version, diagnostics.to_vec());
        self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
    }

    pub(crate) fn clear_stored_diagnostics(&mut self, server: &str) {
        self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
        self.semantic.diagnostics.clear_server(server);
    }

    // ---- typing hooks -------------------------------------------------------

    /// Called after a typing command was applied to `id`.
    pub(crate) fn semantics_typed(&mut self, id: DocumentId, typed: Option<&str>, deleted: bool) {
        self.semantic.touched = true;
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        let Some(key) = doc.service.clone() else {
            return;
        };
        let triggers = self.services.trigger_characters(&key);
        let caret = doc.selection.head;
        // Signature help.
        if let Some(text) = typed {
            if text == ")"
                && self
                    .semantic
                    .signature
                    .as_ref()
                    .is_some_and(|s| s.doc == id)
            {
                self.semantic.signature = None;
                self.cancel_semantic(SemanticOp::SignatureHelp);
            } else if triggers.signature.iter().any(|t| t == text)
                || (self.semantic.signature.is_some()
                    && triggers.signature_retrigger.iter().any(|t| t == text))
            {
                let retrigger = self.semantic.signature.is_some();
                let _ = self.request_signature_help(id, Some(text.to_owned()), retrigger);
            }
        }
        // Completion.
        let active = self
            .semantic
            .completion
            .as_ref()
            .is_some_and(|c| c.doc == id);
        if active {
            if self.completion_context_valid() {
                self.completion_refilter();
                let session = self.semantic.completion.as_ref().expect("active");
                if session.is_incomplete && !session.loading && typed.is_some() {
                    self.schedule_completion(id, CompletionTrigger::Incomplete);
                }
                return;
            }
            self.completion_close();
        }
        if deleted || !self.settings.editor.auto_completion {
            return;
        }
        let Some(text) = typed else {
            return;
        };
        if triggers.completion.iter().any(|t| t == text) {
            self.semantic.completion_due = None;
            let _ = self.request_completion(id, CompletionTrigger::Character(text.to_owned()));
        } else if text.chars().all(is_word) && !text.is_empty() {
            // Only identifiers trigger automatically, after a pause.
            let _ = caret;
            self.schedule_completion(id, CompletionTrigger::Invoked);
        } else {
            self.semantic.completion_due = None;
        }
    }

    fn schedule_completion(&mut self, id: DocumentId, trigger: CompletionTrigger) {
        let delay = Duration::from_millis(self.settings.editor.completion_delay_ms.min(2_000));
        self.semantic.completion_due = Some((id, Instant::now() + delay, trigger));
    }

    /// An outstanding request of `op`, if any (tests and status).
    pub fn pending_request(&self, op: SemanticOp) -> Option<&RequestTicket> {
        self.semantic.pending.get(&op).map(|p| &p.ticket)
    }

    // ---- completion -----------------------------------------------------------

    /// Ask for completions at the caret (Ctrl+Space, or automatically).
    pub fn request_completion(
        &mut self,
        id: DocumentId,
        trigger: CompletionTrigger,
    ) -> Result<(), String> {
        self.semantic.touched = true;
        if let Some((typed, after_quote, items)) = self.structured_completions(id) {
            self.start_structured_completion(id, typed, after_quote, items);
            return Ok(());
        }
        if self.request_embedded_completion(id)
            || self.request_analysis_completion(id)
            || self.request_key_completion(id, &trigger)
        {
            return Ok(());
        }
        self.request_server_completion(id, trigger)
    }

    /// Completion from the language server, with the live templates.
    fn request_server_completion(
        &mut self,
        id: DocumentId,
        trigger: CompletionTrigger,
    ) -> Result<(), String> {
        if let Err(err) = self.semantic_target(id, SemanticOp::Completion) {
            // No server to ask: the fast path alone (live templates), or
            // why there is nothing.
            return if self.start_template_completion(id) {
                Ok(())
            } else {
                Err(err)
            };
        }
        let fast = self.template_completion_items(id);
        let doc = &self.documents[&id];
        let caret = doc.selection.head;
        let line = doc.text.char_to_line(caret);
        let line_start = doc.text.line_to_char(line);
        let mut anchor = caret;
        while anchor > line_start && doc.text.char_at(anchor - 1).is_some_and(is_word) {
            anchor -= 1;
        }
        let p = doc.text.char_to_utf16(caret);
        let session = CompletionSession {
            doc: id,
            key: Some(doc.service.clone().expect("checked")),
            anchor,
            request_caret: caret,
            request_revision: doc.revision(),
            line,
            line_prefix: doc.text.slice_to_string(line_start..anchor),
            // The fast path first: templates show while the server works.
            resolved: vec![true; fast.len()],
            items: fast,
            is_incomplete: false,
            loading: true,
            filtered: Vec::new(),
            selected: 0,
        };
        // Keep showing the old list while a refresh for the same word loads.
        let keep = self
            .semantic
            .completion
            .as_ref()
            .is_some_and(|c| c.doc == id && c.anchor == anchor && c.line == line);
        if keep {
            let old = self.semantic.completion.as_mut().expect("checked");
            old.request_caret = caret;
            old.request_revision = session.request_revision;
            old.loading = true;
        } else {
            self.cancel_semantic(SemanticOp::CompletionResolve);
            self.semantic.completion = Some(session);
            self.completion_refilter();
        }
        let request = SemanticRequest::Completion {
            position: lsp_types::Position::new(p.line, p.character),
            trigger,
        };
        if let Err(err) = self.send_semantic(id, request, Purpose::Plain) {
            self.semantic.completion = None;
            return Err(err);
        }
        Ok(())
    }

    /// Open the popup with proposals the core made (no server request).
    pub(crate) fn start_structured_completion(
        &mut self,
        id: DocumentId,
        typed: usize,
        after_quote: bool,
        items: Vec<crate::session::supporting::StructuredCompletion>,
    ) {
        self.semantic.touched = true;
        self.cancel_semantic(SemanticOp::CompletionResolve);
        let doc = &self.documents[&id];
        let caret = doc.selection.head;
        let anchor = caret.saturating_sub(typed);
        let line = doc.text.char_to_line(caret);
        let line_start = doc.text.line_to_char(line);
        let position = |offset: usize| {
            let p = doc.text.char_to_utf16(offset);
            lsp_types::Position::new(p.line, p.character)
        };
        let end = if after_quote { caret + 1 } else { caret };
        let range = lsp_types::Range::new(position(anchor), position(end));
        let items: Vec<CompletionItem> = items
            .into_iter()
            .map(|c| CompletionItem {
                label: c.label.clone(),
                kind: Some(c.kind),
                detail: c.detail,
                documentation: c.documentation.map(|d| {
                    lsp_types::Documentation::MarkupContent(lsp_types::MarkupContent {
                        kind: lsp_types::MarkupKind::Markdown,
                        value: d,
                    })
                }),
                deprecated: Some(c.deprecated),
                filter_text: Some(c.label),
                text_edit: Some(CompletionTextEdit::Edit(lsp_types::TextEdit {
                    range,
                    new_text: c.insert,
                })),
                ..CompletionItem::default()
            })
            .collect();
        let session = CompletionSession {
            doc: id,
            key: None,
            anchor,
            request_caret: caret,
            request_revision: doc.revision(),
            line,
            line_prefix: doc.text.slice_to_string(line_start..anchor),
            resolved: vec![true; items.len()],
            items,
            is_incomplete: false,
            loading: false,
            filtered: Vec::new(),
            selected: 0,
        };
        self.semantic.completion = Some(session);
        self.completion_refilter();
    }

    /// The fast-path completion items of `id`: its live templates (not
    /// the surround ones), each replacing the typed word; labelled
    /// "Template" and ranked after other items with the same score.
    fn template_completion_items(&self, id: DocumentId) -> Vec<CompletionItem> {
        self.templates_for(id)
            .into_iter()
            .filter(|t| !t.surround)
            .take(MAX_TEMPLATE_COMPLETIONS)
            .map(|t| CompletionItem {
                label: t.prefix.clone(),
                kind: Some(lsp_types::CompletionItemKind::SNIPPET),
                detail: Some(if t.description.is_empty() {
                    "Template".to_owned()
                } else {
                    format!("Template: {}", t.description)
                }),
                filter_text: Some(t.prefix),
                sort_text: Some(format!("~{:04}", t.index)),
                data: Some(serde_json::json!({ "soriteTemplate": t.index })),
                ..CompletionItem::default()
            })
            .collect()
    }

    /// Open the popup with the templates alone (no server to ask);
    /// false when none applies.
    fn start_template_completion(&mut self, id: DocumentId) -> bool {
        let items = self.template_completion_items(id);
        let Some(doc) = self.documents.get(&id) else {
            return false;
        };
        let caret = doc.selection.head;
        let line = doc.text.char_to_line(caret);
        let line_start = doc.text.line_to_char(line);
        let mut anchor = caret;
        while anchor > line_start && doc.text.char_at(anchor - 1).is_some_and(is_word) {
            anchor -= 1;
        }
        let typed = doc.text.slice_to_string(anchor..caret).to_lowercase();
        if typed.is_empty()
            || !items
                .iter()
                .any(|i| i.label.to_lowercase().starts_with(&typed))
        {
            return false;
        }
        let (revision, line_prefix) =
            (doc.revision(), doc.text.slice_to_string(line_start..anchor));
        self.cancel_semantic(SemanticOp::CompletionResolve);
        self.semantic.completion = Some(CompletionSession {
            doc: id,
            key: None,
            anchor,
            request_caret: caret,
            request_revision: revision,
            line,
            line_prefix,
            resolved: vec![true; items.len()],
            items,
            is_incomplete: false,
            loading: false,
            filtered: Vec::new(),
            selected: 0,
        });
        self.completion_refilter();
        true
    }

    /// The completion popup's content, if it is open.
    pub fn completion(&self) -> Option<CompletionView> {
        let session = self.semantic.completion.as_ref()?;
        let entries = session
            .filtered
            .iter()
            .take(MAX_VISIBLE_COMPLETIONS)
            .map(|&i| {
                let item = &session.items[i];
                CompletionEntry {
                    label: item.label.clone(),
                    kind: kind_label(item.kind),
                    detail: item.detail.clone(),
                    documentation: documentation_text(&item.documentation),
                    deprecated: item.deprecated == Some(true)
                        || item
                            .tags
                            .as_ref()
                            .is_some_and(|t| t.contains(&lsp_types::CompletionItemTag::DEPRECATED)),
                }
            })
            .collect::<Vec<_>>();
        if entries.is_empty() && !session.loading {
            return None;
        }
        Some(CompletionView {
            doc: session.doc,
            anchor: session.anchor,
            selected: session.selected.min(entries.len().saturating_sub(1)),
            entries,
            loading: session.loading,
        })
    }

    pub fn completion_close(&mut self) {
        self.semantic.touched = true;
        self.semantic.completion = None;
        self.semantic.completion_due = None;
        self.cancel_semantic(SemanticOp::Completion);
        self.cancel_semantic(SemanticOp::CompletionResolve);
    }

    /// Move the selection in the completion list (wraps around).
    pub fn completion_select(&mut self, delta: isize) {
        self.semantic.touched = true;
        let Some(session) = self.semantic.completion.as_mut() else {
            return;
        };
        let len = session.filtered.len().min(MAX_VISIBLE_COMPLETIONS);
        if len == 0 {
            return;
        }
        session.selected = (session.selected as isize + delta).rem_euclid(len as isize) as usize;
        self.resolve_selected_completion();
    }

    /// Insert the selected completion. Edits are checked against the
    /// current text; stale or overlapping edits are refused, not guessed.
    pub fn completion_accept(&mut self) -> Result<(), String> {
        self.semantic.touched = true;
        let Some(session) = self.semantic.completion.as_ref() else {
            return Ok(());
        };
        let Some(&index) = session.filtered.get(session.selected) else {
            return Ok(());
        };
        // Details (such as an import) may come only from resolving.
        if !session.resolved[index]
            && self
                .services
                .supports_opt(session.key.as_ref(), SemanticOp::CompletionResolve)
        {
            let item = Box::new(session.items[index].clone());
            let doc = session.doc;
            return self.send_semantic(
                doc,
                SemanticRequest::CompletionResolve(item),
                Purpose::ResolveAccept(index),
            );
        }
        self.insert_completion(index)
    }

    fn resolve_selected_completion(&mut self) {
        self.semantic.touched = true;
        let Some(session) = self.semantic.completion.as_ref() else {
            return;
        };
        let Some(&index) = session.filtered.get(session.selected) else {
            return;
        };
        if session.resolved[index]
            || !self
                .services
                .supports_opt(session.key.as_ref(), SemanticOp::CompletionResolve)
        {
            return;
        }
        let item = Box::new(session.items[index].clone());
        let doc = session.doc;
        let _ = self.send_semantic(
            doc,
            SemanticRequest::CompletionResolve(item),
            Purpose::ResolveView(index),
        );
    }

    /// Is the caret still completing the word the list was asked for?
    fn completion_context_valid(&self) -> bool {
        let Some(session) = &self.semantic.completion else {
            return false;
        };
        let Some(doc) = self.documents.get(&session.doc) else {
            return false;
        };
        let caret = doc.selection.head;
        if !doc.selection.is_empty() || doc.text.char_to_line(caret) != session.line {
            return false;
        }
        let line_start = doc.text.line_to_char(session.line);
        if caret < session.anchor
            || session.anchor < line_start
            || doc.text.slice_to_string(line_start..session.anchor) != session.line_prefix
        {
            return false;
        }
        // Keys of structured files may contain `-` and `.`.
        let structured = session.key.is_none();
        doc.text
            .slice_to_string(session.anchor..caret)
            .chars()
            .all(|c| is_word(c) || (structured && matches!(c, '-' | '.')))
    }

    fn completion_refilter(&mut self) {
        self.semantic.touched = true;
        let Some(session) = self.semantic.completion.as_mut() else {
            return;
        };
        let Some(doc) = self.documents.get(&session.doc) else {
            return;
        };
        let typed = doc.text.slice_to_string(session.anchor..doc.selection.head);
        let mut scored: Vec<(i64, usize)> = session
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let key = item.filter_text.as_deref().unwrap_or(&item.label);
                if typed.is_empty() {
                    return Some((0, i));
                }
                let prefix = key.to_lowercase().starts_with(&typed.to_lowercase());
                fuzzy_score(&typed, key).map(|s| (s + if prefix { 1_000 } else { 0 }, i))
            })
            .collect();
        let items = &session.items;
        scored.sort_by(|(a, i), (b, j)| {
            let key = |k: usize| items[k].sort_text.as_deref().unwrap_or(&items[k].label);
            let pre = |k: usize| items[k].preselect != Some(true);
            b.cmp(a)
                .then_with(|| pre(*i).cmp(&pre(*j)))
                .then_with(|| key(*i).cmp(key(*j)))
        });
        let previous = session.filtered.get(session.selected).copied();
        session.filtered = scored.into_iter().map(|(_, i)| i).collect();
        session.selected = previous
            .and_then(|p| session.filtered.iter().position(|&i| i == p))
            .filter(|_| !typed.is_empty())
            .unwrap_or(0);
    }

    fn insert_completion(&mut self, index: usize) -> Result<(), String> {
        self.semantic.touched = true;
        let session = self.semantic.completion.take().expect("checked by caller");
        self.semantic.completion_due = None;
        self.cancel_semantic(SemanticOp::Completion);
        self.cancel_semantic(SemanticOp::CompletionResolve);
        let doc = self
            .documents
            .get(&session.doc)
            .ok_or("the document was closed")?;
        let item = &session.items[index];
        let caret = doc.selection.head;
        if let Some(template) = template_index(item) {
            // A template replaces the typed word, indented like its line.
            if caret < session.anchor || doc.revision() < session.request_revision {
                return Err("the text changed".into());
            }
            return self.expand_template(session.doc, template, session.anchor..caret);
        }
        let unchanged = doc.revision() == session.request_revision;
        // Convert a server position that was computed for the request
        // text. Positions are trusted on unchanged lines and before the
        // anchor on the completion line; elsewhere only if nothing changed.
        let convert = |p: lsp_types::Position, extend: bool| -> Option<usize> {
            let line = p.line as usize;
            let offset = doc.text.checked_utf16_to_char(to_utf16(p))?;
            if extend && offset == session.request_caret.min(doc.text.len_chars()) && !unchanged {
                return Some(caret);
            }
            if unchanged || line != session.line || offset <= session.anchor {
                return Some(offset);
            }
            if offset == session.request_caret {
                // The server's range ends where the caret was: extend it
                // over what was typed since.
                return Some(caret);
            }
            None
        };
        let (range, new_text) = match &item.text_edit {
            Some(CompletionTextEdit::Edit(edit)) => {
                let start = convert(edit.range.start, false);
                let end = convert(edit.range.end, true);
                match (start, end) {
                    (Some(s), Some(e))
                        if s <= e && s <= caret && e >= session.anchor.min(caret) =>
                    {
                        (s..e.max(caret), edit.new_text.clone())
                    }
                    _ => {
                        return Err(format!(
                            "`{}` has an edit outside the current text",
                            item.label
                        ));
                    }
                }
            }
            Some(CompletionTextEdit::InsertAndReplace(edit)) => {
                // Insert mode: replace what is before the caret only.
                let start = convert(edit.insert.start, false);
                let end = convert(edit.insert.end, true);
                match (start, end) {
                    (Some(s), Some(e)) if s <= e && s <= caret => {
                        (s..e.max(caret), edit.new_text.clone())
                    }
                    _ => {
                        return Err(format!(
                            "`{}` has an edit outside the current text",
                            item.label
                        ));
                    }
                }
            }
            None => (
                session.anchor..caret,
                item.insert_text
                    .clone()
                    .unwrap_or_else(|| item.label.clone()),
            ),
        };
        let (text, caret_in_text, fields) =
            if item.insert_text_format == Some(InsertTextFormat::SNIPPET) {
                // Variables the core knows nothing about use their defaults.
                match expand_snippet_fields(&new_text, &|_| None) {
                    Some(e) => (e.text, e.caret, e.fields),
                    None => {
                        let label = item.label.clone();
                        let len = label.chars().count();
                        (label, len, Vec::new())
                    }
                }
            } else {
                let len = new_text.chars().count();
                (new_text, len, Vec::new())
            };
        let mut edits = vec![TextChange::chars(range.clone(), text)];
        for extra in item.additional_text_edits.iter().flatten() {
            let start = convert(extra.range.start, false);
            let end = convert(extra.range.end, false);
            match (start, end) {
                (Some(s), Some(e)) if s <= e => {
                    edits.push(TextChange::chars(s..e, extra.new_text.clone()))
                }
                _ => {
                    return Err(format!(
                        "`{}` has an additional edit that no longer fits the text",
                        item.label
                    ));
                }
            }
        }
        // Where the caret lands: inside the main edit, shifted by
        // additional edits placed before it.
        let shift: isize = edits[1..]
            .iter()
            .filter_map(|e| match &e.range {
                ChangeRange::Chars(r) if r.end <= range.start => {
                    Some(e.new_text.chars().count() as isize - r.len() as isize)
                }
                _ => None,
            })
            .sum();
        let doc_id = session.doc;
        let proposal = EditProposal {
            kind: Default::default(),
            title: format!("Complete `{}`", item.label),
            source: match &session.key {
                Some(key) => ProposalSource::LanguageServer(key.server_id.clone()),
                None => ProposalSource::User,
            },
            explanation: String::new(),
            evidence: Vec::new(),
            resources: Vec::new(),
            changes: vec![FileChange {
                target: ChangeTarget::Document {
                    id: doc_id,
                    revision: doc.revision(),
                },
                edits,
            }],
        };
        self.apply_local(&proposal)?;
        let base = (range.start as isize + shift) as usize;
        self.start_snippet(doc_id, base, caret_in_text, fields);
        if item.command.is_some() {
            log::debug!("completion command for `{}` not run", item.label);
        }
        Ok(())
    }

    /// After inserting snippet text at `base`: select its first tab stop
    /// (linked places as several selections) and offer the stops, or put
    /// the caret at `caret` (within the text) when there are none.
    pub(crate) fn start_snippet(
        &mut self,
        doc_id: DocumentId,
        base: usize,
        caret: usize,
        fields: Vec<Vec<Range<usize>>>,
    ) {
        self.semantic.touched = true;
        let fields = snippet_session(fields, caret, base);
        let Some(doc) = self.documents.get_mut(&doc_id) else {
            return;
        };
        let len = doc.text.len_chars();
        let mut ranges = fields.first().into_iter().flatten().map(|r| Selection {
            anchor: r.start.min(len),
            head: r.end.min(len),
        });
        doc.selection = ranges
            .next()
            .unwrap_or(Selection::caret((base + caret).min(len)));
        doc.secondary_selections = ranges.collect();
        self.semantic.snippet = (fields.len() > 1).then(|| SnippetFields {
            doc: doc_id,
            revision: doc.revision(),
            fields,
        });
    }

    /// Apply a single-document proposal as one undo step, outside the
    /// multi-file journal (completion, formatting).
    pub(crate) fn apply_local(&mut self, proposal: &EditProposal) -> Result<(), String> {
        let id = self
            .apply_proposal(proposal, &|_, _| true)
            .map_err(|conflicts| {
                conflicts
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ")
            })?;
        self.journal.discard(id);
        Ok(())
    }

    // ---- hover and signature help --------------------------------------------

    /// Ask for hover information at a char offset (pointer rest).
    pub fn request_hover(&mut self, id: DocumentId, offset: usize) -> Result<(), String> {
        self.semantic.touched = true;
        if self.serves_structure(id) {
            self.semantic.hover = self.structured_hover(id, offset).map(|text| HoverInfo {
                doc: id,
                offset,
                text,
            });
            return Ok(());
        }
        if self.serves_table(id) {
            self.semantic.hover = self.table_hover(id, offset).map(|text| HoverInfo {
                doc: id,
                offset,
                text,
            });
            return Ok(());
        }
        if self
            .semantic
            .hover
            .as_ref()
            .is_some_and(|h| h.doc == id && h.offset == offset)
        {
            return Ok(());
        }
        if self
            .semantic
            .pending
            .get(&SemanticOp::Hover)
            .is_some_and(|p| p.ticket.document == id && p.ticket.caret == Some(offset))
        {
            return Ok(());
        }
        let doc = self.documents.get(&id).ok_or("no document")?;
        let p = doc.text.char_to_utf16(offset.min(doc.text.len_chars()));
        self.semantic.hover = None;
        self.send_semantic(
            id,
            SemanticRequest::Hover {
                position: lsp_types::Position::new(p.line, p.character),
            },
            Purpose::Plain,
        )?;
        // Hover is bound to the pointer position, recorded in `caret`.
        if let Some(p) = self.semantic.pending.get_mut(&SemanticOp::Hover) {
            p.ticket.caret = Some(offset);
        }
        Ok(())
    }

    // ---- outline and occurrences --------------------------------------------

    /// Ask for the document's outline. Kept until the document changes;
    /// asking again for the same revision is free.
    pub fn request_outline(&mut self, id: DocumentId) -> Result<(), String> {
        if self.request_structured_outline(id) || self.request_analysis_outline(id) {
            return Ok(());
        }
        let doc = self.documents.get(&id).ok_or("no document")?;
        let revision = doc.revision();
        if self
            .semantic
            .outline
            .as_ref()
            .is_some_and(|o| o.doc == id && o.revision == revision)
        {
            return Ok(());
        }
        if self
            .semantic
            .pending
            .get(&SemanticOp::DocumentSymbols)
            .is_some_and(|p| p.ticket.document == id && p.ticket.revision == revision)
        {
            return Ok(());
        }
        self.send_semantic(id, SemanticRequest::DocumentSymbols, Purpose::Plain)
    }

    /// Store an outline produced by the core itself (structured files).
    pub(crate) fn semantic_set_outline(&mut self, outline: Outline) {
        self.semantic.touched = true;
        self.semantic.outline = Some(outline);
    }

    /// Store folds produced by the core itself (structured files).
    pub(crate) fn semantic_set_folds(&mut self, folds: Folds) {
        self.semantic.touched = true;
        self.semantic.folds = Some(folds);
    }

    /// Whether the stored outline (`outline`) or folds belong to `id`.
    pub(crate) fn semantic_holds(&self, id: DocumentId, outline: bool) -> bool {
        if outline {
            self.semantic.outline.as_ref().is_some_and(|o| o.doc == id)
        } else {
            self.semantic.folds.as_ref().is_some_and(|f| f.doc == id)
        }
    }

    /// Drop the stored outline (`outline`) or folds of `id`, so the next
    /// request asks whoever serves them now.
    pub(crate) fn semantic_forget(&mut self, id: DocumentId, outline: bool) {
        if self.semantic_holds(id, outline) {
            if outline {
                self.semantic.outline = None;
            } else {
                self.semantic.folds = None;
            }
            self.semantic.touched = true;
        }
    }

    /// The latest outline for `id`, if it matches the document's revision.
    pub fn outline(&self, id: DocumentId) -> Option<&Outline> {
        let revision = self.documents.get(&id)?.revision();
        self.semantic
            .outline
            .as_ref()
            .filter(|o| o.doc == id && o.revision == revision)
    }

    /// The document the stored outline belongs to (current or not).
    pub fn outline_document(&self) -> Option<DocumentId> {
        self.semantic.outline.as_ref().map(|o| o.doc)
    }

    /// The document the stored occurrences belong to (current or not).
    pub fn occurrences_document(&self) -> Option<DocumentId> {
        self.semantic.occurrences.as_ref().map(|o| o.doc)
    }

    /// Ask for the occurrences of the symbol at a char offset.
    pub fn request_occurrences(&mut self, id: DocumentId, offset: usize) -> Result<(), String> {
        self.semantic.touched = true;
        let doc = self.documents.get(&id).ok_or("no document")?;
        let revision = doc.revision();
        if self
            .semantic
            .occurrences
            .as_ref()
            .is_some_and(|o| o.doc == id && o.revision == revision && o.offset == offset)
        {
            return Ok(());
        }
        let p = doc.text.char_to_utf16(offset.min(doc.text.len_chars()));
        self.semantic.occurrences = None;
        self.send_semantic(
            id,
            SemanticRequest::DocumentHighlight {
                position: lsp_types::Position::new(p.line, p.character),
            },
            Purpose::Plain,
        )?;
        if let Some(p) = self
            .semantic
            .pending
            .get_mut(&SemanticOp::DocumentHighlight)
        {
            p.ticket.caret = Some(offset);
        }
        Ok(())
    }

    /// Ask for the server's folding ranges (kept per revision).
    pub fn request_folds(&mut self, id: DocumentId) -> Result<(), String> {
        if self.request_structured_folds(id) || self.request_analysis_folds(id) {
            return Ok(());
        }
        let doc = self.documents.get(&id).ok_or("no document")?;
        let revision = doc.revision();
        if self.folds(id).is_some()
            || self
                .semantic
                .pending
                .get(&SemanticOp::FoldingRanges)
                .is_some_and(|p| p.ticket.document == id && p.ticket.revision == revision)
        {
            return Ok(());
        }
        self.send_semantic(id, SemanticRequest::FoldingRanges, Purpose::Plain)
    }

    pub fn folds(&self, id: DocumentId) -> Option<&Folds> {
        let revision = self.documents.get(&id)?.revision();
        self.semantic
            .folds
            .as_ref()
            .filter(|f| f.doc == id && f.revision == revision)
    }

    pub fn folds_document(&self) -> Option<DocumentId> {
        self.semantic.folds.as_ref().map(|f| f.doc)
    }

    /// Ask for inlay hints in a char range (the visible lines). Hints
    /// already held for a range covering it are kept.
    pub fn request_inlay_hints(
        &mut self,
        id: DocumentId,
        range: Range<usize>,
    ) -> Result<(), String> {
        self.semantic.touched = true;
        if self
            .inlay_hints(id)
            .is_some_and(|h| h.range.start <= range.start && range.end <= h.range.end)
        {
            return Ok(());
        }
        let doc = self.documents.get(&id).ok_or("no document")?;
        let len = doc.text.len_chars();
        let (start, end) = (
            range.start.min(len),
            range.end.min(len).max(range.start.min(len)),
        );
        let a = doc.text.char_to_utf16(start);
        let b = doc.text.char_to_utf16(end);
        self.send_semantic(
            id,
            SemanticRequest::InlayHints {
                range: lsp_types::Range::new(
                    lsp_types::Position::new(a.line, a.character),
                    lsp_types::Position::new(b.line, b.character),
                ),
            },
            Purpose::Plain,
        )?;
        // A newer request supersedes the pending one, so one range is enough.
        self.semantic.hints_asked = Some(start..end);
        Ok(())
    }

    pub fn inlay_hints(&self, id: DocumentId) -> Option<&InlayHints> {
        let revision = self.documents.get(&id)?.revision();
        self.semantic
            .hints
            .as_ref()
            .filter(|h| h.doc == id && h.revision == revision)
    }

    pub fn hints_document(&self) -> Option<DocumentId> {
        self.semantic.hints.as_ref().map(|h| h.doc)
    }

    /// Ask for semantic tokens of the current revision: a delta against the
    /// last set when the server offers deltas and the set is from the same
    /// server run, otherwise the whole set.
    pub fn request_semantic_tokens(&mut self, id: DocumentId) -> Result<(), String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        let revision = doc.revision();
        if self.semantic_tokens(id).is_some() {
            return Ok(());
        }
        let in_flight = [SemanticOp::SemanticTokens, SemanticOp::SemanticTokensDelta]
            .iter()
            .any(|op| {
                self.semantic
                    .pending
                    .get(op)
                    .is_some_and(|p| p.ticket.document == id && p.ticket.revision == revision)
            });
        if in_flight {
            return Ok(());
        }
        self.cancel_semantic(SemanticOp::SemanticTokens);
        self.cancel_semantic(SemanticOp::SemanticTokensDelta);
        let previous = self
            .semantic
            .tokens
            .as_ref()
            .filter(|t| t.doc == id)
            .and_then(|t| t.result_id.clone())
            .filter(|_| {
                self.semantic_target(id, SemanticOp::SemanticTokensDelta)
                    .is_ok()
            });
        if let Some(previous) = previous {
            self.send_semantic(
                id,
                SemanticRequest::SemanticTokensDelta { previous },
                Purpose::Plain,
            )?;
            self.semantic.token_requests.1 += 1;
        } else {
            self.send_semantic(id, SemanticRequest::SemanticTokens, Purpose::Plain)?;
            self.semantic.token_requests.0 += 1;
        }
        Ok(())
    }

    /// Ask for code lenses (kept per revision; resolved a few at a time).
    pub fn request_code_lenses(&mut self, id: DocumentId) -> Result<(), String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        let revision = doc.revision();
        if self.code_lenses(id).is_some()
            || self
                .semantic
                .pending
                .get(&SemanticOp::CodeLens)
                .is_some_and(|p| p.ticket.document == id && p.ticket.revision == revision)
        {
            return Ok(());
        }
        self.send_semantic(id, SemanticRequest::CodeLens, Purpose::Plain)
    }

    /// Code lenses for `id` at its current revision.
    pub fn code_lenses(&self, id: DocumentId) -> Option<&[LensItem]> {
        let revision = self.documents.get(&id)?.revision();
        self.semantic
            .lenses
            .as_ref()
            .filter(|l| l.doc == id && l.revision == revision)
            .map(|l| l.items.as_slice())
    }

    pub fn lenses_document(&self) -> Option<DocumentId> {
        self.semantic.lenses.as_ref().map(|l| l.doc)
    }

    /// The tab stops of the snippet a completion just inserted, while the
    /// document is still at that revision (the editor maps them itself
    /// from then on).
    pub fn snippet_fields(&self, id: DocumentId) -> Option<&SnippetFields> {
        let revision = self.documents.get(&id)?.revision();
        self.semantic
            .snippet
            .as_ref()
            .filter(|f| f.doc == id && f.revision == revision)
    }

    pub fn snippet_document(&self) -> Option<DocumentId> {
        self.semantic.snippet.as_ref().map(|f| f.doc)
    }

    /// Run lens `index`: only allowlisted client commands (a location
    /// list); anything else is refused, never sent back to the server.
    pub fn run_code_lens(&mut self, id: DocumentId, index: usize) -> Result<(), String> {
        self.semantic.touched = true;
        let revision = self.documents.get(&id).ok_or("no document")?.revision();
        let held = self
            .semantic
            .lenses
            .as_ref()
            .filter(|l| l.doc == id && l.revision == revision)
            .ok_or("the code lenses are out of date")?;
        let lens = held.raw.get(index).ok_or("no such code lens")?;
        let command = lens
            .command
            .as_ref()
            .ok_or("this code lens has no action")?;
        if !self
            .client_lens_commands()
            .contains(&command.command.as_str())
        {
            return Err(format!(
                "“{}” asks the language server to run `{}`; server commands are not run",
                command.title, command.command
            ));
        }
        let locations = ide_languages::lsp::semantic::command_locations(command)
            .ok_or("the code lens has no locations")?;
        let title = command.title.clone();
        let mut locations = locations;
        locations.truncate(ide_languages::lsp::semantic::MAX_LOCATIONS);
        let (items, _) = self.location_items(locations);
        if items.is_empty() {
            return Err("nothing to show".into());
        }
        self.semantic.locations = Some(LocationList {
            references: true,
            title,
            items,
            ..Default::default()
        });
        Ok(())
    }

    /// Lens commands the editor runs itself: the generic ones and every
    /// registered provider's.
    pub fn client_lens_commands(&self) -> Vec<&'static str> {
        let mut commands = GENERIC_LENS_COMMANDS.to_vec();
        for provider in self.providers.iter() {
            commands.extend_from_slice(provider.client_lens_commands());
        }
        commands
    }

    fn lens_item(
        text: &ide_text::Document,
        lens: &lsp_types::CodeLens,
        runnable_commands: &[&str],
    ) -> Option<LensItem> {
        let s = text.checked_utf16_to_char(to_utf16(lens.range.start))?;
        let e = text
            .checked_utf16_to_char(to_utf16(lens.range.end))
            .unwrap_or(s);
        let title = lens.command.as_ref().map(|c| {
            let mut t: String = c
                .title
                .chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect();
            // Codicon markers such as `$(play)` mean nothing here.
            while let Some(a) = t.find("$(") {
                let Some(b) = t[a..].find(')') else { break };
                t.replace_range(a..a + b + 1, "");
            }
            t.trim().to_owned()
        });
        let runnable = lens
            .command
            .as_ref()
            .is_some_and(|c| runnable_commands.contains(&c.command.as_str()));
        Some(LensItem {
            range: s..e.max(s),
            title: title.filter(|t| !t.is_empty()),
            runnable,
        })
    }

    /// Resolve the next lens without a command, one request at a time.
    fn resolve_next_lens(&mut self, id: DocumentId) {
        self.semantic.touched = true;
        let Some(held) = self.semantic.lenses.as_mut().filter(|l| l.doc == id) else {
            return;
        };
        if held.resolved >= MAX_LENS_RESOLVE {
            return;
        }
        let Some(index) = held
            .raw
            .iter()
            .position(|l| l.command.is_none() && l.data.is_some())
        else {
            return;
        };
        held.resolved += 1;
        let lens = held.raw[index].clone();
        if self
            .semantic_target(id, SemanticOp::CodeLensResolve)
            .is_err()
        {
            return;
        }
        if let Err(err) = self.send_semantic(
            id,
            SemanticRequest::CodeLensResolve(Box::new(lens)),
            Purpose::Lens(index),
        ) {
            log::debug!("code lens not resolved: {err}");
        }
    }

    /// Semantic tokens for `id` at its current revision.
    pub fn semantic_tokens(&self, id: DocumentId) -> Option<&SemanticTokens> {
        let revision = self.documents.get(&id)?.revision();
        self.semantic
            .tokens
            .as_ref()
            .filter(|t| t.doc == id && t.revision == revision)
    }

    pub fn tokens_document(&self) -> Option<DocumentId> {
        self.semantic.tokens.as_ref().map(|t| t.doc)
    }

    /// (full, delta) semantic token requests sent so far.
    pub fn semantic_token_requests(&self) -> (u64, u64) {
        self.semantic.token_requests
    }

    /// Ask for the whole token set again (a delta could not be applied).
    fn retry_full_tokens(&mut self, id: DocumentId) {
        self.semantic.touched = true;
        if let Some(t) = &mut self.semantic.tokens
            && t.doc == id
        {
            t.result_id = None;
        }
        if let Err(err) = self.request_semantic_tokens(id) {
            log::debug!("semantic tokens not asked again: {err}");
        }
    }

    /// Occurrences for `id`, if they match the document's revision.
    pub fn occurrences(&self, id: DocumentId) -> Option<&Occurrences> {
        let revision = self.documents.get(&id)?.revision();
        self.semantic
            .occurrences
            .as_ref()
            .filter(|o| o.doc == id && o.revision == revision)
    }

    pub fn hover(&self) -> Option<&HoverInfo> {
        self.semantic.hover.as_ref()
    }

    pub fn clear_hover(&mut self) {
        self.semantic.touched = true;
        self.semantic.hover = None;
        self.cancel_semantic(SemanticOp::Hover);
    }

    pub fn request_signature_help(
        &mut self,
        id: DocumentId,
        trigger_character: Option<String>,
        is_retrigger: bool,
    ) -> Result<(), String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        let p = doc.text.char_to_utf16(doc.selection.head);
        self.send_semantic(
            id,
            SemanticRequest::SignatureHelp {
                position: lsp_types::Position::new(p.line, p.character),
                trigger_character,
                is_retrigger,
            },
            Purpose::Plain,
        )
    }

    pub fn signature_help(&self) -> Option<&SignatureInfo> {
        self.semantic.signature.as_ref()
    }

    pub fn close_signature_help(&mut self) {
        self.semantic.touched = true;
        self.semantic.signature = None;
        self.cancel_semantic(SemanticOp::SignatureHelp);
    }

    // ---- navigation -------------------------------------------------------------

    /// Request the definition of the symbol at the caret. One result
    /// navigates; several open a [`LocationList`].
    pub fn goto_definition(&mut self, id: DocumentId) -> Result<(), String> {
        self.semantic.touched = true;
        let head = self.documents.get(&id).ok_or("no document")?.selection.head;
        if self.serves_structure(id)
            && (self.api_definition(id)
                || self.json_schema_definition(id)
                || self.structured_definition(id))
        {
            return Ok(());
        }
        if self.gherkin_definition(id) || self.localization_definition(id) {
            return Ok(());
        }
        if self.analysis_navigates(id) {
            return self.analysis_definition(id);
        }
        // A dependency in a manifest goes to its lockfile entry, and back.
        if self.go_to_dependency_counterpart(id).is_ok() {
            return Ok(());
        }
        if self.serves_structure(id)
            && let Some(list) = self.pattern_locations(id)
        {
            if list.items.is_empty() {
                self.notices
                    .push(Notice::Info(format!("{}: no files to open", list.title)));
            } else {
                self.semantic.locations = Some(list);
            }
            return Ok(());
        }
        if let Some(dest) = self.markdown_link_at(id, head) {
            let events = self.follow_markdown_link(id, &dest)?;
            self.pending_events.extend(events);
            (self.waker)();
            return Ok(());
        }
        let doc = self.documents.get(&id).ok_or("no document")?;
        let p = doc.text.char_to_utf16(doc.selection.head);
        self.send_semantic(
            id,
            SemanticRequest::Definition {
                position: lsp_types::Position::new(p.line, p.character),
            },
            Purpose::Plain,
        )
    }

    /// Implementations of the symbol at the caret: one navigates, several
    /// become a location list.
    pub fn go_to_implementations(&mut self, id: DocumentId) -> Result<(), String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        let p = doc.text.char_to_utf16(doc.selection.head);
        let request = SemanticRequest::Implementation {
            position: lsp_types::Position::new(p.line, p.character),
        };
        if self.search_runs(id, &request) {
            return Ok(());
        }
        self.send_semantic(id, request.clone(), Purpose::Plain)?;
        self.start_fanout(id, &request, self.next_tag);
        Ok(())
    }

    /// Whether the document's running server answers the request behind a
    /// server-specific command (macro expansion, header and source
    /// switching, includes), so menus list it only where it works.
    pub fn server_extension_available(&self, id: DocumentId, command: &str) -> bool {
        let op = match command {
            crate::commands::ids::EXPAND_MACRO => SemanticOp::ExpandMacro,
            crate::commands::ids::SWITCH_SOURCE_HEADER => SemanticOp::SwitchSourceHeader,
            crate::commands::ids::SHOW_INCLUDES => SemanticOp::DocumentLinks,
            crate::commands::ids::INSPECT_QUERIES => return self.reads_queries(id),
            _ => return true,
        };
        self.documents
            .get(&id)
            .and_then(|d| d.service.as_ref())
            .is_some_and(|key| self.services.supports(key, op))
    }

    /// The expansion of the macro call at the caret, from a server that
    /// expands macros (rust-analyzer), shown like hover (P4-022).
    pub fn expand_macro(&mut self, id: DocumentId) -> Result<(), String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        let p = doc.text.char_to_utf16(doc.selection.head);
        self.send_semantic(
            id,
            SemanticRequest::ExpandMacro {
                position: lsp_types::Position::new(p.line, p.character),
            },
            Purpose::Plain,
        )
    }

    /// Go from a source file to its header or back, as the language
    /// server pairs them through the compile database (clangd). One
    /// answer opens the file; none says so (P4-022).
    pub fn switch_source_header(&mut self, id: DocumentId) -> Result<(), String> {
        self.send_semantic(id, SemanticRequest::SwitchSourceHeader, Purpose::Plain)
    }

    /// The files the document includes, resolved by the language server
    /// for the active configuration (clangd's `#include` links), as a
    /// location list (P4-022).
    pub fn show_includes(&mut self, id: DocumentId) -> Result<(), String> {
        self.send_semantic(id, SemanticRequest::DocumentLinks, Purpose::Plain)
    }

    /// A call or type hierarchy list for the symbol at the caret: the
    /// server's item there, then its callers, callees, supertypes or
    /// subtypes as a location list.
    pub fn show_hierarchy(&mut self, id: DocumentId, kind: Hierarchy) -> Result<(), String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        let p = doc.text.char_to_utf16(doc.selection.head);
        let position = lsp_types::Position::new(p.line, p.character);
        let request = match kind {
            Hierarchy::IncomingCalls | Hierarchy::OutgoingCalls => {
                SemanticRequest::PrepareCallHierarchy { position }
            }
            Hierarchy::Supertypes | Hierarchy::Subtypes => {
                SemanticRequest::PrepareTypeHierarchy { position }
            }
        };
        self.send_semantic(id, request, Purpose::Hierarchy(kind))
    }

    pub fn find_references(&mut self, id: DocumentId) -> Result<(), String> {
        self.semantic.touched = true;
        if self.localization_references(id) {
            return Ok(());
        }
        if self.serves_structure(id) {
            if self.api_uses(id) || self.json_schema_uses(id) {
                return Ok(());
            }
            if let Some(list) = self.structured_references(id) {
                self.semantic.locations = Some(list);
            }
            return Ok(());
        }
        if self.gherkin_references(id) {
            return Ok(());
        }
        if self.analysis_navigates(id) {
            match self.analysis_references(id)? {
                Some(list) => self.semantic.locations = Some(list),
                None => self
                    .notices
                    .push(Notice::Info("No references found".into())),
            }
            return Ok(());
        }
        let doc = self.documents.get(&id).ok_or("no document")?;
        let p = doc.text.char_to_utf16(doc.selection.head);
        let request = SemanticRequest::References {
            position: lsp_types::Position::new(p.line, p.character),
            include_declaration: true,
        };
        if self.search_runs(id, &request) {
            return Ok(());
        }
        self.send_semantic(id, request.clone(), Purpose::Plain)?;
        self.start_fanout(id, &request, self.next_tag);
        self.start_usage_relations(id, self.next_tag);
        Ok(())
    }

    /// Ask the language server for the definitions (or references) of
    /// the symbol at `position` (zero-based line, UTF-16 column) for AI
    /// tool call `call`. The answer is kept for
    /// [`take_tool_locations`](Self::take_tool_locations); it never moves
    /// the caret or opens a list. A newer request of the same kind, an
    /// edit of the document or a permission change makes it an error.
    pub fn request_tool_locations(
        &mut self,
        id: DocumentId,
        position: Utf16Position,
        references: bool,
        call: u64,
    ) -> Result<(), String> {
        let position = lsp_types::Position::new(position.line, position.character);
        let request = if references {
            SemanticRequest::References {
                position,
                include_declaration: true,
            }
        } else {
            SemanticRequest::Definition { position }
        };
        self.send_semantic(id, request, Purpose::Tool(call))
    }

    /// The finished answer for AI tool call `call`, once.
    pub fn take_tool_locations(&mut self, call: u64) -> Option<Result<Vec<LocationItem>, String>> {
        self.semantic.tool_locations.remove(&call)
    }

    /// Stop waiting for AI tool call `call`.
    pub fn cancel_tool_locations(&mut self, call: u64) {
        let ops: Vec<SemanticOp> = self
            .semantic
            .pending
            .iter()
            .filter(|(_, p)| p.purpose == Purpose::Tool(call))
            .map(|(op, _)| *op)
            .collect();
        for op in ops {
            self.cancel_semantic(op);
        }
        self.semantic.tool_locations.remove(&call);
    }

    /// Definitions or references waiting to be chosen from.
    pub fn locations(&self) -> Option<&LocationList> {
        self.semantic.locations.as_ref()
    }

    pub fn close_locations(&mut self) {
        self.semantic.locations = None;
    }

    /// Offer `list` to choose from, as definitions do (other subsystems'
    /// navigation, such as dependency manifests and lockfiles).
    pub(crate) fn show_locations(&mut self, list: LocationList) {
        self.semantic.touched = true;
        self.semantic.locations = Some(list);
    }

    /// Go to entry `index` of the location list (which stays open).
    pub fn open_location(&mut self, index: usize) -> Vec<IdeEvent> {
        let mut events = Vec::new();
        let Some(item) = self
            .semantic
            .locations
            .as_ref()
            .and_then(|l| l.items.get(index))
            .cloned()
        else {
            return events;
        };
        self.go_to_path(&item.path, item.position, &mut events);
        events
    }

    /// Open `path` (if needed) with the caret at `position`.
    pub(crate) fn go_to_path(
        &mut self,
        path: &Path,
        position: Utf16Position,
        events: &mut Vec<IdeEvent>,
    ) {
        if let Some(target) = self
            .documents
            .values()
            .find(|d| d.path == path)
            .map(|d| d.id)
        {
            self.reveal(target, position, events);
            events.push(IdeEvent::Navigate(target));
        } else if let Err(err) = self.start_open(path, Some(position)) {
            events.push(IdeEvent::Notice(Notice::Error(err.to_string())));
        }
    }

    fn location_items(&self, locations: Vec<lsp_types::Location>) -> (Vec<LocationItem>, usize) {
        let mut skipped = 0;
        let mut items: Vec<LocationItem> = locations
            .into_iter()
            .filter_map(|l| {
                let Some(path) = uri_to_path(&l.uri) else {
                    skipped += 1;
                    return None;
                };
                let position = to_utf16(l.range.start);
                let preview = self
                    .documents
                    .values()
                    .find(|d| d.path == path)
                    .and_then(|d| {
                        d.text
                            .line(position.line as usize)
                            .map(|line| line.to_string().trim().chars().take(200).collect())
                    });
                Some(LocationItem {
                    path,
                    position,
                    preview,
                    ..Default::default()
                })
            })
            .collect();
        items.sort_by(|a, b| {
            (a.path.as_path(), a.position.line, a.position.character).cmp(&(
                b.path.as_path(),
                b.position.line,
                b.position.character,
            ))
        });
        items.dedup();
        (items, skipped)
    }

    // ---- formatting, rename, code actions -------------------------------------

    pub fn format_document(&mut self, id: DocumentId) -> Result<(), String> {
        if self.serves_structure(id)
            && let Some(result) = self.format_structured(id)
        {
            return result;
        }
        if let Some(result) = self.request_analysis_format(id, None) {
            return result;
        }
        let f = self.formatting_of(id)?;
        self.send_semantic(
            id,
            SemanticRequest::Formatting {
                tab_size: f.tab_size,
                insert_spaces: f.insert_spaces,
            },
            Purpose::Plain,
        )
    }

    /// Indentation and format-on-save for the document's language.
    pub fn formatting_of(
        &self,
        id: DocumentId,
    ) -> Result<crate::config::LanguageFormatting, String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        let mut formatting = self.settings.formatting_for(doc.language.as_str());
        // EditorConfig wins over settings for the files it covers.
        let config = self.editorconfig_of(id);
        // The text's own indentation wins over the editor's defaults, but
        // not over a language setting or EditorConfig (P4-023).
        let explicit = self
            .settings
            .language
            .get(doc.language.as_str())
            .is_some_and(|l| l.tab_size.is_some() || l.insert_spaces.is_some())
            || config.indent_style.is_some()
            || config.indent_size.is_some();
        if self.settings.editor.detect_indentation
            && !explicit
            && let Some(unit) = doc.detected_indent
        {
            match unit {
                ide_text::IndentUnit::Spaces(n) => {
                    formatting.insert_spaces = true;
                    formatting.tab_size = u32::from(n).clamp(1, 16);
                }
                ide_text::IndentUnit::Tab => formatting.insert_spaces = false,
            }
        }
        if let Some(style) = config.indent_style {
            formatting.insert_spaces = style == crate::editorconfig::IndentStyle::Space;
        }
        if let Some(size) = config.indent_size {
            formatting.tab_size = size.clamp(1, 16);
        }
        Ok(formatting)
    }

    /// Format a char range (the selection) with the server.
    pub fn format_range(&mut self, id: DocumentId, range: Range<usize>) -> Result<(), String> {
        if let Some(result) = self.request_analysis_format(id, Some(range.clone())) {
            return result;
        }
        let f = self.formatting_of(id)?;
        let doc = self.documents.get(&id).ok_or("no document")?;
        let len = doc.text.len_chars();
        if range.start > range.end || range.end > len {
            return Err("the range is outside the document".into());
        }
        let a = doc.text.char_to_utf16(range.start);
        let b = doc.text.char_to_utf16(range.end);
        self.send_semantic(
            id,
            SemanticRequest::RangeFormatting {
                range: lsp_types::Range::new(
                    lsp_types::Position::new(a.line, a.character),
                    lsp_types::Position::new(b.line, b.character),
                ),
                tab_size: f.tab_size,
                insert_spaces: f.insert_spaces,
            },
            Purpose::Plain,
        )
    }

    /// Save, formatting first when format on save is on for the document's
    /// language and its server can format. The save happens whatever the
    /// formatter answers (or if it fails).
    pub fn save_formatted_async(&mut self, id: DocumentId) -> Result<(), crate::background::Busy> {
        let wants = self.formatting_of(id).is_ok_and(|f| f.format_on_save)
            && !self.is_saving(id)
            && self.semantic_target(id, SemanticOp::Formatting).is_ok();
        if wants
            && let Ok(f) = self.formatting_of(id)
            && self
                .send_semantic(
                    id,
                    SemanticRequest::Formatting {
                        tab_size: f.tab_size,
                        insert_spaces: f.insert_spaces,
                    },
                    Purpose::SaveAfter,
                )
                .is_ok()
        {
            return Ok(());
        }
        self.save_async(id)
    }

    /// Whether a format-on-save is waiting for the server (then saving).
    pub fn formatting_before_save(&self, id: DocumentId) -> bool {
        self.semantic
            .pending
            .get(&SemanticOp::Formatting)
            .is_some_and(|p| p.ticket.document == id && p.purpose == Purpose::SaveAfter)
    }

    fn save_after_format(&mut self, id: DocumentId, events: &mut Vec<IdeEvent>) {
        if self.save_async(id).is_err() {
            events.push(IdeEvent::Notice(Notice::Warning(
                "The file was formatted but a save is already running".into(),
            )));
        }
    }

    /// Start renaming the symbol at the caret. With `prepareRename` the
    /// server says what can be renamed; otherwise the word at the caret is
    /// used. The target appears in [`Ide::rename_target`].
    pub fn prepare_rename(&mut self, id: DocumentId) -> Result<(), String> {
        if self.serves_structure(id) && self.api_prepare_rename(id) {
            return Ok(());
        }
        let (key, _) = self.semantic_target(id, SemanticOp::Rename)?;
        self.refuse_unapplied_context(id, "rename")?;
        self.refactoring_ready(&key, "rename")?;
        let doc = &self.documents[&id];
        // With a selected name, its start: the caret after it is outside
        // the identifier for some servers (csharp-ls).
        let at = if doc.selection.is_empty() {
            doc.selection.head
        } else {
            doc.selection.range().start
        };
        if self.services.supports(&key, SemanticOp::PrepareRename) {
            let p = doc.text.char_to_utf16(at);
            return self.send_semantic(
                id,
                SemanticRequest::PrepareRename {
                    position: lsp_types::Position::new(p.line, p.character),
                },
                Purpose::Plain,
            );
        }
        let range = doc.text.word_range_at(at);
        if range.is_empty() {
            return Err("Put the caret on a symbol to rename it".into());
        }
        self.semantic.rename = Some(RenameTarget {
            doc: id,
            placeholder: doc.text.slice_to_string(range.clone()),
            range,
        });
        Ok(())
    }

    pub fn rename_target(&self) -> Option<&RenameTarget> {
        self.semantic.rename.as_ref()
    }

    pub fn cancel_rename(&mut self) {
        self.semantic.rename = None;
        self.cancel_semantic(SemanticOp::PrepareRename);
        self.cancel_semantic(SemanticOp::Rename);
    }

    /// Send a structural search-and-replace rule to the server of `doc`
    /// (P4-019), from the caret.
    pub(crate) fn send_structural(
        &mut self,
        doc: DocumentId,
        query: String,
        _replace: bool,
    ) -> Result<(), String> {
        let d = self.documents.get(&doc).ok_or("the document was closed")?;
        let p = d.text.char_to_utf16(d.selection.head);
        self.send_semantic(
            doc,
            SemanticRequest::StructuralReplace {
                query,
                position: lsp_types::Position::new(p.line, p.character),
            },
            Purpose::Structural,
        )
    }

    /// Ask the server to rename the prepared target; the result is proposed
    /// for review ([`IdeEvent::Review`]).
    pub fn rename(&mut self, new_name: &str) -> Result<(), String> {
        let new_name = new_name.trim();
        if new_name.is_empty() {
            return Err("The new name is empty".into());
        }
        let target = self.semantic.rename.take().ok_or("nothing to rename")?;
        if self.serves_structure(target.doc) && self.api_rename(&target, new_name) {
            return Ok(());
        }
        self.refuse_unapplied_context(target.doc, "rename")?;
        let doc = self
            .documents
            .get(&target.doc)
            .ok_or("the document was closed")?;
        let p = doc.text.char_to_utf16(target.range.start);
        self.send_semantic(
            target.doc,
            SemanticRequest::Rename {
                position: lsp_types::Position::new(p.line, p.character),
                new_name: new_name.to_owned(),
            },
            Purpose::Rename {
                start: target.range.start,
                end: target.range.end,
            },
        )
    }

    /// Whether a rename answer changes the name it was asked for. JDT LS
    /// renames the class around a method when it has not read the last
    /// edit yet (P4H-008), and moves the file with it.
    fn renames(&self, id: DocumentId, name: Range<usize>, proposal: &EditProposal) -> bool {
        let Some(doc) = self.documents.get(&id) else {
            return false;
        };
        proposal
            .changes
            .iter()
            .filter(|c| match &c.target {
                ChangeTarget::Document { id: other, .. } => *other == id,
                ChangeTarget::File { path, .. } | ChangeTarget::NewFile { path } => {
                    *path == doc.path
                }
            })
            .flat_map(|c| &c.edits)
            .any(|edit| {
                let range = match &edit.range {
                    ChangeRange::Chars(r) => r.clone(),
                    ChangeRange::Utf16(a, b) => {
                        let at = |p| doc.text.checked_utf16_to_char(p);
                        match (at(*a), at(*b)) {
                            (Some(a), Some(b)) => a..b,
                            _ => return false,
                        }
                    }
                    ChangeRange::LineColumns { line, columns } => {
                        let Some(start) =
                            (*line < doc.text.len_lines()).then(|| doc.text.line_to_char(*line))
                        else {
                            return false;
                        };
                        start + columns.start..start + columns.end
                    }
                };
                if range.end < name.start || range.start > name.end {
                    return false;
                }
                if range.start >= name.start && range.end <= name.end {
                    return true;
                }
                // Several places in one edit: the text between them, and
                // perhaps the name, is written again as it was.
                let old = doc.text.slice_to_string(range.clone());
                let before = doc
                    .text
                    .slice_to_string(range.start..name.start.max(range.start));
                !keeps_word(&old, before.len(), &edit.new_text)
            })
    }

    /// Ask for code actions (quick fixes) at the selection, passing the
    /// diagnostics that overlap it.
    pub fn request_code_actions(&mut self, id: DocumentId) -> Result<(), String> {
        self.request_code_actions_in(id, ActionScope::All)
    }

    /// Ask for the code actions of one scope: at the selection, or for the
    /// whole document (imports, fix all). The answer is filtered to the
    /// scope; a whole-document scope with exactly one action proposes it
    /// for review at once.
    pub fn request_code_actions_in(
        &mut self,
        id: DocumentId,
        scope: ActionScope,
    ) -> Result<(), String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        let range = if scope.whole_document() {
            0..doc.text.len_chars()
        } else {
            doc.selection.range()
        };
        let own = if self.serves_structure(id) {
            // Structured files the core serves get its own quick fixes.
            Some(self.structured_code_actions(id, range.clone()))
        } else {
            self.analysis_code_actions(id, &range)
        };
        // Nobody else answers for a file without a language server.
        let alone = || {
            let served = self.documents.get(&id).is_some_and(|d| d.service.is_some());
            let some = || {
                !self.accessibility_actions(id, &range).is_empty()
                    || !self.gherkin_actions(id, &range).is_empty()
            };
            (!served && some()).then(Vec::new)
        };
        if let Some(actions) = own.or_else(alone) {
            let key = ServiceKey {
                root: PathBuf::new(),
                server_id: "Sorite".into(),
                target: crate::targets::ExecutionTarget::Local,
            };
            let mut events = Vec::new();
            self.present_code_actions(id, key, scope, actions, &mut events);
            self.pending_events.extend(events);
            (self.waker)();
            return Ok(());
        }
        self.refuse_unapplied_context(id, "offer code actions")?;
        let doc = self.documents.get(&id).ok_or("no document")?;
        let limit = if scope.whole_document() { 500 } else { 50 };
        let start = doc.text.char_to_utf16(range.start);
        let end = doc.text.char_to_utf16(range.end);
        let lsp_range = lsp_types::Range::new(
            lsp_types::Position::new(start.line, start.character),
            lsp_types::Position::new(end.line, end.character),
        );
        let overlaps = |r: &lsp_types::Range| r.start <= lsp_range.end && r.end >= lsp_range.start;
        // The server's own objects (with `code` and `data`) when they are
        // for this exact text; otherwise the live diagnostics, which have
        // followed the edits made since.
        let stored = self
            .semantic
            .diagnostics
            .files
            .get(&doc.path)
            .filter(|f| f.version.is_some_and(|v| v == doc.lsp_version()));
        let diagnostics: Vec<lsp_types::Diagnostic> = match stored {
            Some(f) => f
                .diagnostics
                .iter()
                .filter(|d| overlaps(&d.range))
                .take(limit)
                .cloned()
                .collect(),
            None => doc
                .diagnostics
                .iter()
                .map(|d| {
                    let s = doc.text.char_to_utf16(d.range.start);
                    let e = doc.text.char_to_utf16(d.range.end);
                    lsp_types::Diagnostic {
                        range: lsp_types::Range::new(
                            lsp_types::Position::new(s.line, s.character),
                            lsp_types::Position::new(e.line, e.character),
                        ),
                        severity: Some(d.severity.to_lsp()),
                        source: d.source.clone(),
                        message: d.message.clone(),
                        ..Default::default()
                    }
                })
                .filter(|d| overlaps(&d.range))
                .take(limit)
                .collect(),
        };
        self.send_semantic(
            id,
            SemanticRequest::CodeActions {
                range: lsp_range,
                diagnostics,
                only: match scope {
                    ActionScope::Operation(op) => self.operation_kinds(id, op),
                    _ => scope
                        .kinds()
                        .map(|k| k.iter().map(|k| (*k).to_owned()).collect()),
                },
            },
            if scope == ActionScope::All {
                Purpose::Plain
            } else {
                Purpose::Actions(scope)
            },
        )
    }

    pub fn code_actions(&self) -> Option<Vec<CodeActionItem>> {
        let menu = self.semantic.code_actions.as_ref()?;
        if let Some((_, inside)) = &menu.group {
            let item = |i: &InnerAction| CodeActionItem {
                title: i.title.clone(),
                kind: None,
                preferred: false,
                disabled: None,
                opens: false,
            };
            return Some(inside.iter().map(item).collect());
        }
        Some(
            menu.actions
                .iter()
                .map(|a| {
                    let group = self.action_group(&menu.key, a);
                    let opens = matches!(group, Some(Ok(_)));
                    let unknown = match group {
                        Some(Err(why)) => Some(format!("not a menu Sorite knows: {why}")),
                        _ => None,
                    };
                    match a {
                        CodeActionOrCommand::Command(c) => CodeActionItem {
                            title: c.title.clone(),
                            kind: None,
                            preferred: false,
                            disabled: unknown.or_else(|| {
                                (!opens && !self.refactor_command_allowed(&menu.key, &c.command))
                                    .then(|| NOT_RUN.into())
                            }),
                            opens,
                        },
                        CodeActionOrCommand::CodeAction(a) => CodeActionItem {
                            title: a.title.clone(),
                            kind: a.kind.as_ref().map(|k| k.as_str().to_owned()),
                            preferred: a.is_preferred == Some(true),
                            disabled: a
                                .disabled
                                .as_ref()
                                .map(|d| d.reason.clone())
                                .or(unknown)
                                .or_else(|| {
                                    (!opens
                                        && a.edit.is_none()
                                        && a.data.is_none()
                                        && a.command.as_ref().is_some_and(|c| {
                                            !self.refactor_command_allowed(&menu.key, &c.command)
                                        }))
                                    .then(|| NOT_RUN.into())
                                }),
                            opens,
                        },
                    }
                })
                .collect(),
        )
    }

    /// The title of the group whose actions [`Ide::code_actions`] lists.
    pub fn code_action_group(&self) -> Option<&str> {
        let menu = self.semantic.code_actions.as_ref()?;
        menu.group.as_ref().map(|(title, _)| title.as_str())
    }

    /// The actions inside `action`, when its command is one the provider
    /// says stands for a menu ([`ide_languages::refactoring::ActionGroups`]);
    /// an error when it is not in the shape the provider knows. The
    /// command itself is never run.
    fn action_group(
        &self,
        key: &ServiceKey,
        action: &CodeActionOrCommand,
    ) -> Option<Result<Vec<InnerAction>, String>> {
        let command = match action {
            CodeActionOrCommand::Command(c) => c,
            CodeActionOrCommand::CodeAction(a) => a.command.as_ref()?,
        };
        let groups = self.semantic_provider_of(&key.server_id)?.action_groups()?;
        groups
            .commands
            .contains(&command.command.as_str())
            .then(|| {
                (groups.open)(
                    &command.command,
                    command.arguments.as_deref().unwrap_or_default(),
                )
            })
    }

    /// Ask the server for the edit of an action inside a group.
    fn choose_inner_action(
        &mut self,
        doc: DocumentId,
        inner: InnerAction,
    ) -> Result<Vec<IdeEvent>, String> {
        let request = if inner.fix_all {
            SemanticRequest::CodeActionFixAll(inner.action)
        } else {
            let action = serde_json::from_value(inner.action)
                .map_err(|e| format!("“{}” is not an action: {e}", inner.title))?;
            SemanticRequest::CodeActionResolve(Box::new(action))
        };
        self.send_semantic(doc, request, Purpose::ResolveApply)?;
        Ok(Vec::new())
    }

    /// The document the open code-action menu belongs to.
    pub fn code_actions_document(&self) -> Option<DocumentId> {
        self.semantic.code_actions.as_ref().map(|m| m.doc)
    }

    pub fn close_code_actions(&mut self) {
        self.semantic.touched = true;
        self.semantic.code_actions = None;
        self.cancel_semantic(SemanticOp::CodeActionResolve);
        self.cancel_semantic(SemanticOp::CodeActionFixAll);
    }

    /// Choose a code action: its edit is proposed for review. Actions that
    /// only run a server command are refused.
    pub fn choose_code_action(&mut self, index: usize) -> Result<Vec<IdeEvent>, String> {
        self.semantic.touched = true;
        let menu = self
            .semantic
            .code_actions
            .clone()
            .ok_or("no code actions")?;
        if let Some((_, inside)) = menu.group {
            let inner = inside.into_iter().nth(index).ok_or("no such action")?;
            self.semantic.code_actions = None;
            return self.choose_inner_action(menu.doc, inner);
        }
        let chosen = menu.actions.get(index).ok_or("no such action")?;
        if let Some(group) = self.action_group(&menu.key, chosen) {
            let title = match chosen {
                CodeActionOrCommand::Command(c) => c.title.clone(),
                CodeActionOrCommand::CodeAction(a) => a.title.clone(),
            };
            let inside = group
                .map_err(|why| format!("“{title}” opens a menu Sorite does not know: {why}"))?;
            if let Some(open) = &mut self.semantic.code_actions {
                open.group = Some((title, inside));
            }
            return Ok(Vec::new());
        }
        let action = match chosen {
            CodeActionOrCommand::Command(c) => {
                // Only a refactoring command its provider allowlists for
                // this server version (P4-014); its edit is reviewed.
                let c = c.clone();
                self.run_refactor_command(&menu.key, &c.title, &c)?;
                self.semantic.code_actions = None;
                return Ok(Vec::new());
            }
            CodeActionOrCommand::CodeAction(a) => a.clone(),
        };
        if let Some(disabled) = &action.disabled {
            return Err(format!(
                "“{}” is unavailable: {}",
                action.title, disabled.reason
            ));
        }
        self.semantic.code_actions = None;
        if action.kind.as_ref().map(|k| k.as_str()) == Some(crate::gherkin::WRITE_KIND) {
            let which = action.data.as_ref().and_then(|d| d.as_str());
            self.run_gherkin_action(menu.doc, which.unwrap_or("one"))?;
            return Ok(Vec::new());
        }
        if action.edit.is_none()
            && action.data.is_none()
            && let Some(command) = action
                .command
                .as_ref()
                .filter(|c| self.refactor_command_allowed(&menu.key, &c.command))
        {
            let command = command.clone();
            self.run_refactor_command(&menu.key, &action.title, &command)?;
            return Ok(Vec::new());
        }
        if action.edit.is_none() && action.data.is_none() && action.command.is_some() {
            return Err(format!(
                "“{}” runs a server command, which Sorite does not do",
                action.title
            ));
        }
        if action.edit.is_none()
            && self
                .services
                .supports(&menu.key, SemanticOp::CodeActionResolve)
        {
            self.send_semantic(
                menu.doc,
                SemanticRequest::CodeActionResolve(Box::new(action)),
                Purpose::ResolveApply,
            )?;
            return Ok(Vec::new());
        }
        let mut events = Vec::new();
        self.propose_code_action(&menu.key, action, &mut events);
        Ok(events)
    }

    /// Show a code-action menu (or propose the single whole-document
    /// action at once).
    pub(crate) fn present_code_actions(
        &mut self,
        id: DocumentId,
        key: ServiceKey,
        scope: ActionScope,
        mut actions: Vec<CodeActionOrCommand>,
        events: &mut Vec<IdeEvent>,
    ) {
        self.semantic.touched = true;
        actions.retain(|a| self.scope_admits(&key, scope, a));
        if scope == ActionScope::All
            && let Some(doc) = self.documents.get(&id)
        {
            let range = doc.selection.range();
            actions.extend(self.accessibility_actions(id, &range));
            actions.extend(self.gherkin_actions(id, &range));
        }
        if scope == ActionScope::SafeFixes {
            self.propose_safe_fixes(&key, actions, events);
            return;
        }
        let runs = |action: &CodeActionOrCommand| match action {
            _ if matches!(self.action_group(&key, action), Some(Err(_))) => false,
            CodeActionOrCommand::CodeAction(a) => {
                a.disabled.is_none()
                    && (a.edit.is_some()
                        || a.data.is_some()
                        || a.command
                            .as_ref()
                            .is_none_or(|c| self.refactor_command_allowed(&key, &c.command)))
            }
            CodeActionOrCommand::Command(c) => {
                self.refactor_command_allowed(&key, &c.command)
                    || self.action_group(&key, action).is_some()
            }
        };
        let usable: Vec<bool> = actions.iter().map(runs).collect();
        if actions.is_empty() {
            events.push(IdeEvent::Notice(Notice::Info(
                if scope == ActionScope::All {
                    "No code actions here".into()
                } else {
                    format!("No {} here", scope.label())
                },
            )));
        } else {
            let operation = matches!(scope, ActionScope::Operation(_));
            let usable_count = usable.iter().filter(|u| **u).count();
            let single = if operation {
                usable_count == 1
            } else {
                scope.whole_document() && actions.len() == 1 && usable[0]
            };
            let index = usable.iter().position(|u| *u).unwrap_or(0);
            self.semantic.code_actions = Some(CodeActionMenu {
                doc: id,
                key,
                actions,
                group: None,
            });
            if single {
                match self.choose_code_action(index) {
                    Ok(more) => events.extend(more),
                    Err(e) => events.push(IdeEvent::Notice(Notice::Error(e))),
                }
            }
        }
    }

    /// The preferred quick fixes of a document as one reviewed change. A
    /// fix whose edits overlap an earlier fix's is left out (and said so):
    /// the preview never holds edits that conflict.
    fn propose_safe_fixes(
        &mut self,
        key: &ServiceKey,
        actions: Vec<CodeActionOrCommand>,
        events: &mut Vec<IdeEvent>,
    ) {
        use crate::transaction::ChangeRange;
        fn overlap(a: &ChangeRange, b: &ChangeRange) -> bool {
            match (a, b) {
                (ChangeRange::Chars(x), ChangeRange::Chars(y)) => {
                    x.start < y.end && y.start < x.end || x.start == y.start
                }
                (ChangeRange::Utf16(xs, xe), ChangeRange::Utf16(ys, ye)) => {
                    xs < ye && ys < xe || xs == ys
                }
                // Mixed units cannot be compared here: treated as overlapping.
                _ => true,
            }
        }
        let mut parts: Vec<crate::transaction::EditProposal> = Vec::new();
        let mut left_out: Vec<String> = Vec::new();
        for action in actions {
            let CodeActionOrCommand::CodeAction(action) = action else {
                continue;
            };
            let Some(edit) = &action.edit else { continue };
            let Ok(mut proposal) = self.proposal_from_lsp(&key.server_id, &action.title, edit)
            else {
                left_out.push(action.title.clone());
                continue;
            };
            if !proposal.resources.is_empty() {
                // A file operation is never part of a batch of safe fixes.
                left_out.push(action.title.clone());
                continue;
            }
            let clashes = proposal.changes.iter().any(|c| {
                parts.iter().flat_map(|p| p.changes.iter()).any(|o| {
                    o.target == c.target
                        && c.edits
                            .iter()
                            .any(|e| o.edits.iter().any(|f| overlap(&e.range, &f.range)))
                })
            });
            if clashes {
                left_out.push(action.title.clone());
                continue;
            }
            proposal.explanation = format!("{} (from {})", action.title, key.server_id);
            proposal.evidence = action
                .diagnostics
                .iter()
                .flatten()
                .map(|d| d.message.clone())
                .collect();
            parts.push(proposal);
        }
        if parts.is_empty() {
            events.push(IdeEvent::Notice(Notice::Info(
                "No safe fixes in this file".into(),
            )));
            return;
        }
        let count = parts.len();
        match crate::refactoring::merge_proposals(&format!("Apply {count} safe fixes"), parts) {
            Ok(mut merged) => {
                merged.explanation = format!(
                    "{count} fixes {} marks as preferred, each from its diagnostic",
                    key.server_id
                );
                if !left_out.is_empty() {
                    merged.evidence.push(format!(
                        "Left out because they overlap another fix or change files: {}",
                        left_out.join("; ")
                    ));
                }
                events.push(IdeEvent::Review(Box::new(merged)));
            }
            Err(e) => events.push(IdeEvent::Notice(Notice::Error(e))),
        }
    }

    fn propose_code_action(
        &mut self,
        key: &ServiceKey,
        action: CodeAction,
        events: &mut Vec<IdeEvent>,
    ) {
        let Some(edit) = &action.edit else {
            if let Some(command) = action
                .command
                .as_ref()
                .filter(|c| self.refactor_command_allowed(key, &c.command))
            {
                let command = command.clone();
                if let Err(e) = self.run_refactor_command(key, &action.title, &command) {
                    events.push(IdeEvent::Notice(Notice::Error(e)));
                }
                return;
            }
            events.push(IdeEvent::Notice(Notice::Warning(format!(
                "“{}” has no edit Sorite can apply",
                action.title
            ))));
            return;
        };
        match self.proposal_from_lsp(&key.server_id, &action.title, edit) {
            // Some actions answer with an edit of nothing (a setting that
            // has no file to be written to).
            Ok(p) if p.resources.is_empty() && p.changes.iter().all(|c| c.edits.is_empty()) => {
                events.push(IdeEvent::Notice(Notice::Info(format!(
                    "“{}” changes nothing here",
                    action.title
                ))));
            }
            Ok(mut proposal) => {
                let ours = action.kind.as_ref().map(|k| k.as_str())
                    == Some(crate::accessibility::FIX_KIND);
                if ours || key.root.as_os_str().is_empty() && key.server_id == "Sorite" {
                    // The core's own fixes for structured files do not
                    // depend on a project's configuration.
                    proposal.kind = crate::transaction::ChangeKind::General;
                }
                proposal.explanation = match &action.kind {
                    Some(kind) if kind.as_str() == crate::accessibility::FIX_KIND => {
                        "From Sorite Accessibility Lens".into()
                    }
                    Some(kind) => format!("Code action ({}) from {}", kind.as_str(), key.server_id),
                    None => format!("Code action from {}", key.server_id),
                };
                proposal.evidence = action
                    .diagnostics
                    .iter()
                    .flatten()
                    .map(|d| d.message.clone())
                    .collect();
                if action.command.is_some() {
                    proposal
                        .evidence
                        .push("The server also asked to run a command; it is not run.".into());
                }
                events.push(IdeEvent::Review(Box::new(proposal)));
            }
            Err(conflict) => events.push(IdeEvent::Notice(Notice::Error(format!(
                "“{}” cannot be applied: {conflict}",
                action.title
            )))),
        }
    }

    // ---- inspections ------------------------------------------------------------

    /// Set a rule's level in the active profile (or the base rules when no
    /// profile is active); `None` removes the override. Saved to
    /// settings.toml and applied to open documents at once.
    pub fn set_inspection_level(
        &mut self,
        rule: &str,
        level: Option<crate::inspections::Level>,
    ) -> Result<(), String> {
        let rule = rule.trim();
        if rule.is_empty() || rule.chars().count() > 200 {
            return Err("the rule name is empty or too long".into());
        }
        let settings = &mut self.settings.inspections;
        let table = if settings.profile.is_empty() {
            &mut settings.rules
        } else {
            settings
                .profiles
                .entry(settings.profile.clone())
                .or_default()
        };
        match level {
            Some(level) => {
                if table.len() >= crate::inspections::MAX_RULES && !table.contains_key(rule) {
                    return Err("too many inspection rules".into());
                }
                table.insert(rule.to_owned(), level);
            }
            None => {
                table.remove(rule);
            }
        }
        self.persist_settings();
        self.reapply_inspections();
        Ok(())
    }

    /// Turn a rule off for files matching `path` (a glob relative to the
    /// workspace folder; empty: every file).
    pub fn suppress_inspection(&mut self, rule: &str, path: &str) -> Result<(), String> {
        let rule = rule.trim();
        if rule.is_empty() || rule.chars().count() > 200 || path.chars().count() > 400 {
            return Err("the rule or path is empty or too long".into());
        }
        if !path.is_empty() && globset::Glob::new(path).is_err() {
            return Err(format!("`{path}` is not a valid pattern"));
        }
        let list = &mut self.settings.inspections.suppress;
        let entry = crate::inspections::Suppression {
            rule: rule.to_owned(),
            path: path.to_owned(),
        };
        if !list.contains(&entry) {
            if list.len() >= crate::inspections::MAX_SUPPRESSIONS {
                return Err("too many suppressions".into());
            }
            list.push(entry);
        }
        self.persist_settings();
        self.reapply_inspections();
        Ok(())
    }

    /// Choose the active inspection profile (empty: none).
    pub fn set_inspection_profile(&mut self, profile: &str) -> Result<(), String> {
        if !profile.is_empty() && !self.inspection_profile_names().iter().any(|n| n == profile) {
            return Err(format!("no inspection profile `{profile}`"));
        }
        self.settings.inspections.profile = profile.to_owned();
        self.persist_settings();
        self.reapply_inspections();
        Ok(())
    }

    /// Convert the open documents' last published diagnostics again (after
    /// the inspection settings changed). Documents whose diagnostics are
    /// for another version wait for the server's next publication.
    pub(crate) fn reapply_inspections(&mut self) {
        // Problems of closed files use the inspection settings too.
        self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
        let mut again = Vec::new();
        for doc in self.documents.values() {
            let (Some(key), Some(uri)) = (doc.service.clone(), doc.uri.clone()) else {
                continue;
            };
            if let Some(stored) = self.semantic.diagnostics.files.get(&doc.path)
                && stored.server == key.server_id
                && stored.version.is_none_or(|v| v == doc.lsp_version())
            {
                again.push((key, uri, stored.version, stored.diagnostics.clone()));
            }
        }
        for (key, uri, version, diagnostics) in again {
            self.apply_diagnostics(&key, &uri, version, diagnostics);
        }
        self.accessibility_settings_changed();
        self.gherkin_settings_changed();
        self.localization_settings_changed();
    }

    /// The diagnostics of `path` that `hazards` name (P4-027): an open
    /// document's live ones (which follow edits), otherwise what the
    /// server last published. Bounded; read only, nothing is asked for.
    pub(crate) fn hazard_candidates(
        &self,
        path: &Path,
        hazards: &[ide_languages::predict::PredictionHazard],
    ) -> Vec<crate::session::prediction_insight::HazardCandidate> {
        use crate::session::prediction_insight::{HazardCandidate, MAX_CANDIDATES};
        use ide_languages::predict::hazard_of;
        let mut out = Vec::new();
        if hazards.is_empty() {
            return out;
        }
        let rule = |source: Option<&str>, code: &str| match source {
            Some(s) => format!("{s}/{code}"),
            None => code.to_owned(),
        };
        if let Some(doc) = self.documents.values().find(|d| d.path == path) {
            for d in &doc.diagnostics {
                if out.len() == MAX_CANDIDATES {
                    break;
                }
                let Some(kind) = hazard_of(hazards, d.source.as_deref(), d.code.as_deref()) else {
                    continue;
                };
                let start = doc.text.char_to_utf16(d.range.start);
                let end = doc.text.char_to_utf16(d.range.end);
                out.push(HazardCandidate {
                    line: start.line + 1,
                    start: (start.line, start.character),
                    end: (end.line, end.character),
                    kind,
                    rule: rule(d.source.as_deref(), d.code.as_deref().unwrap_or_default()),
                    message: d.message.clone(),
                });
            }
            return out;
        }
        if let Some(stored) = self.semantic.diagnostics.files.get(path) {
            for d in &stored.diagnostics {
                if out.len() == MAX_CANDIDATES {
                    break;
                }
                let code = d.code.as_ref().map(super::code_text);
                let Some(kind) = hazard_of(hazards, d.source.as_deref(), code.as_deref()) else {
                    continue;
                };
                out.push(HazardCandidate {
                    line: d.range.start.line + 1,
                    start: (d.range.start.line, d.range.start.character),
                    end: (d.range.end.line, d.range.end.character),
                    kind,
                    rule: rule(d.source.as_deref(), code.as_deref().unwrap_or_default()),
                    message: d.message.clone(),
                });
            }
        }
        out
    }

    // ---- problems ---------------------------------------------------------------

    /// Problems in the folder, grouped by file: most severe files first.
    /// Open documents use their live diagnostics (which follow edits);
    /// other files use what the server last published.
    pub fn problems(&self) -> Vec<ProblemFile> {
        let mut files: Vec<ProblemFile> = Vec::new();
        let families = self.inspection_families();
        let certainty = |source: Option<&str>, code: Option<&str>| {
            ide_languages::inspections::family_of(&families, source, code).map(|f| f.certainty)
        };
        for doc in self.documents.values() {
            if doc.diagnostics.is_empty() {
                continue;
            }
            let mut text: Option<String> = None;
            let problems = doc
                .diagnostics
                .iter()
                .map(|d| {
                    let (certainty, caveat) = trusted(
                        certainty(d.source.as_deref(), d.code.as_deref()),
                        self.unused_trust(
                            &doc.path,
                            Some(text.get_or_insert_with(|| doc.text.text())),
                            d.source.as_deref(),
                            d.code.as_deref(),
                        ),
                    );
                    Problem {
                        severity: d.severity,
                        message: d.message.clone(),
                        source: d.source.clone(),
                        code: d.code.clone(),
                        position: doc.text.char_to_utf16(d.range.start),
                        certainty,
                        caveat,
                    }
                })
                .collect();
            files.push(ProblemFile {
                path: doc.path.clone(),
                open: Some(doc.id),
                problems,
            });
        }
        for (path, stored) in &self.semantic.diagnostics.files {
            if self
                .documents
                .values()
                .any(|d| &d.path == path && d.service.is_some())
            {
                continue;
            }
            if self.server_diagnostics_hidden(self.languages.detect(path).id.as_str()) {
                continue;
            }
            let inspections = self.inspections_for(path);
            files.push(ProblemFile {
                path: path.clone(),
                open: None,
                problems: stored
                    .diagnostics
                    .iter()
                    .filter_map(|d| {
                        let code = d.code.as_ref().map(super::code_text);
                        let relative = match self.owner_root(path) {
                            Some(w) => path.strip_prefix(w.root()).unwrap_or(path),
                            None => path.as_path(),
                        };
                        let severity = inspections.severity(
                            Severity::from_lsp(d.severity),
                            d.source.as_deref(),
                            code.as_deref(),
                            relative,
                        )?;
                        let (certainty, caveat) = trusted(
                            certainty(d.source.as_deref(), code.as_deref()),
                            self.unused_trust(path, None, d.source.as_deref(), code.as_deref()),
                        );
                        Some(Problem {
                            severity,
                            message: d.message.clone(),
                            source: d.source.clone(),
                            certainty,
                            caveat,
                            code,
                            position: to_utf16(d.range.start),
                        })
                    })
                    .collect(),
            });
        }
        // Boundary rule violations (P4-031), at the declaring manifest.
        let mut more = Vec::new();
        for v in &self.semantic.architecture.report().violations {
            let problem = Problem {
                severity: v.severity,
                message: v.message.clone(),
                source: Some(crate::architecture::SOURCE.to_owned()),
                code: Some(v.code()),
                position: Utf16Position {
                    line: v.line,
                    character: 0,
                },
                certainty: None,
                caveat: None,
            };
            more.push((v.path.clone(), problem));
        }
        // What the last look at a project's injection found (P4E-061).
        more.extend(self.injection_problems());
        for (path, problem) in more {
            match files.iter_mut().find(|f| f.path == path) {
                Some(file) => {
                    // An open manifest may already show it in the editor.
                    if !file.problems.contains(&problem) {
                        file.problems.push(problem);
                    }
                }
                None => files.push(ProblemFile {
                    path,
                    open: None,
                    problems: vec![problem],
                }),
            }
        }
        for file in &mut files {
            file.problems.sort_by(|a, b| {
                a.severity.rank().cmp(&b.severity.rank()).then(
                    (a.position.line, a.position.character)
                        .cmp(&(b.position.line, b.position.character)),
                )
            });
        }
        files.sort_by(|a, b| {
            let worst = |f: &ProblemFile| f.problems.first().map_or(9, |p| p.severity.rank());
            worst(a).cmp(&worst(b)).then_with(|| a.path.cmp(&b.path))
        });
        files
    }

    /// Files whose diagnostics were not stored because the limit was hit.
    pub fn problems_dropped(&self) -> usize {
        self.semantic.diagnostics.dropped_files
    }

    /// Open a problem's file at its position.
    pub fn open_problem(&mut self, path: &Path, position: Utf16Position) -> Vec<IdeEvent> {
        let mut events = Vec::new();
        self.go_to_path(path, position, &mut events);
        events
    }

    // ---- answers ----------------------------------------------------------------

    pub(crate) fn finish_semantic(
        &mut self,
        tag: u64,
        op: SemanticOp,
        generation: u64,
        result: Result<SemanticResponse, String>,
        events: &mut Vec<IdeEvent>,
    ) {
        self.semantic.touched = true;
        if op == SemanticOp::WorkspaceSymbols {
            self.finish_symbols(tag, generation, result, events);
            return;
        }
        if op == SemanticOp::WillRenameFiles {
            self.finish_file_move(tag, generation, result, events);
            return;
        }
        if self.finish_fanout(tag, generation, &result) {
            events.push(IdeEvent::Changed);
            return;
        }
        if self.owns_hierarchy_tag(tag) {
            self.finish_hierarchy(tag, op, generation, result);
            events.push(IdeEvent::Changed);
            return;
        }
        let Some(pending) = self.semantic.pending.get(&op) else {
            return; // cancelled or superseded
        };
        if pending.ticket.id != tag {
            return;
        }
        let pending = self.semantic.pending.remove(&op).expect("checked");
        self.search_ended(&pending);
        if let Some(epoch) = pending.readiness
            && result.is_ok()
            && let Some(why) = self.readiness_lost(&pending.key, epoch)
        {
            if let Purpose::Tool(call) = pending.purpose {
                self.semantic.tool_locations.insert(call, Err(why.clone()));
            }
            events.push(IdeEvent::Notice(Notice::Warning(format!(
                "The {} was not used: {why}",
                op.label()
            ))));
            events.push(IdeEvent::Changed);
            return;
        }
        // A hierarchy level asked for a list arrives as items.
        let result = result.map(|r| ide_languages::lsp::semantic::hierarchy_locations(op, r));
        let doc = self.documents.get(&pending.ticket.document);
        let current = Current {
            epoch: self.permission_epoch,
            revision: doc.map(|d| d.revision()),
            caret: if matches!(op, SemanticOp::Hover | SemanticOp::DocumentHighlight) {
                pending.ticket.caret
            } else {
                doc.map(|d| d.selection.head)
            },
            generation,
        };
        // Completion lists survive typing in the same word; the session
        // checks that itself.
        let stale = match op {
            SemanticOp::Completion | SemanticOp::CompletionResolve => {
                if current.epoch != pending.ticket.epoch {
                    Some("the workspace or its permissions changed")
                } else if current.generation != pending.ticket.generation {
                    Some("the language server restarted")
                } else if !self.completion_context_valid() {
                    Some("the caret left the word")
                } else {
                    None
                }
            }
            _ => pending.ticket.stale_reason(&current),
        };
        let edited = current
            .revision
            .is_some_and(|r| r != pending.ticket.revision);
        // Only the edit: everything else would make the answer another.
        let kept = op == SemanticOp::References
            && pending.purpose == Purpose::Plain
            && edited
            && pending
                .ticket
                .stale_reason(&Current {
                    revision: Some(pending.ticket.revision),
                    ..current
                })
                .is_none();
        let stale = stale.filter(|_| !kept);
        if op == SemanticOp::QueryFacts {
            let ticket = pending.ticket;
            self.finish_queries(
                ticket.document,
                ticket.revision.0,
                generation,
                stale,
                result,
            );
            events.push(IdeEvent::Changed);
            return;
        }
        if let Purpose::Tool(call) = pending.purpose {
            let outcome = match (stale, result) {
                (Some(reason), _) => Err(format!("stale: {reason}")),
                (None, Err(message)) => Err(message),
                (None, Ok(SemanticResponse::Locations(locations))) => {
                    Ok(self.location_items(locations).0)
                }
                (None, Ok(_)) => Err("unexpected language server answer".into()),
            };
            self.semantic.tool_locations.insert(call, outcome);
            events.push(IdeEvent::Changed);
            return;
        }
        if let Some(reason) = stale {
            log::debug!("dropped a {} result: {reason}", op.label());
            if pending.purpose == Purpose::SaveAfter {
                self.save_after_format(pending.ticket.document, events);
            }
            if op == SemanticOp::Completion {
                self.semantic.completion = None;
            }
            return;
        }
        let response = match result {
            Ok(response) => response,
            Err(message) if pending.purpose == Purpose::SaveAfter => {
                events.push(IdeEvent::Notice(Notice::Warning(format!(
                    "Saved without formatting: {message}"
                ))));
                self.save_after_format(pending.ticket.document, events);
                return;
            }
            Err(message) if op == SemanticOp::SemanticTokensDelta && message != "cancelled" => {
                // The server forgot the base (or refused the delta).
                log::debug!("semantic tokens delta failed: {message}");
                self.retry_full_tokens(pending.ticket.document);
                return;
            }
            Err(message) if op == SemanticOp::SelectionRanges => {
                // The syntax tree's ranges still apply.
                log::debug!("selection ranges failed: {message}");
                self.selection_server_answer(
                    pending.ticket.document,
                    pending.ticket.revision,
                    None,
                );
                return;
            }
            Err(message) => {
                if op == SemanticOp::Completion
                    && let Some(session) = &mut self.semantic.completion
                {
                    session.loading = false;
                }
                // Background queries fail quietly; user actions say why.
                if !background_query(op) || message != "cancelled" {
                    if matches!(
                        op,
                        SemanticOp::Hover
                            | SemanticOp::DocumentSymbols
                            | SemanticOp::DocumentHighlight
                            | SemanticOp::FoldingRanges
                            | SemanticOp::InlayHints
                            | SemanticOp::SemanticTokens
                            | SemanticOp::SemanticTokensDelta
                            | SemanticOp::CodeLens
                            | SemanticOp::CodeLensResolve
                            | SemanticOp::SignatureHelp
                            | SemanticOp::Completion
                            | SemanticOp::CompletionResolve
                    ) {
                        log::debug!("{} failed: {message}", op.label());
                    } else {
                        events.push(IdeEvent::Notice(Notice::Error(format!(
                            "{} failed: {message}",
                            capitalise(op.label())
                        ))));
                    }
                }
                events.push(IdeEvent::Changed);
                return;
            }
        };
        let id = pending.ticket.document;
        match response {
            SemanticResponse::Completion {
                items,
                is_incomplete,
            } => {
                if let Some(session) = &mut self.semantic.completion {
                    // The item the person has selected stays selected when
                    // the server's items arrive (P4-023 progressive
                    // completion); the fast-path templates stay after them.
                    let chosen = session
                        .filtered
                        .get(session.selected)
                        .filter(|_| session.selected > 0)
                        .map(|&i| session.items[i].label.clone());
                    let fast: Vec<CompletionItem> = session
                        .items
                        .drain(..)
                        .filter(is_template_item)
                        .filter(|t| !items.iter().any(|s| s.label == t.label))
                        .collect();
                    session.resolved = vec![false; items.len()];
                    session
                        .resolved
                        .extend(std::iter::repeat_n(true, fast.len()));
                    session.items = items;
                    session.items.extend(fast);
                    session.is_incomplete = is_incomplete;
                    session.loading = false;
                    session.selected = 0;
                    self.completion_refilter();
                    if let Some(label) = chosen
                        && let Some(session) = &mut self.semantic.completion
                        && let Some(at) = session
                            .filtered
                            .iter()
                            .take(MAX_VISIBLE_COMPLETIONS)
                            .position(|&i| session.items[i].label == label)
                    {
                        session.selected = at;
                    }
                    self.resolve_selected_completion();
                }
            }
            SemanticResponse::CompletionItem(item) => {
                let index = match pending.purpose {
                    Purpose::ResolveView(i) | Purpose::ResolveAccept(i) => i,
                    _ => return,
                };
                if let Some(session) = &mut self.semantic.completion
                    && index < session.items.len()
                {
                    session.items[index] = *item;
                    session.resolved[index] = true;
                }
                if matches!(pending.purpose, Purpose::ResolveAccept(_))
                    && let Err(err) = self.insert_completion(index)
                {
                    events.push(IdeEvent::Notice(Notice::Warning(err)));
                }
            }
            SemanticResponse::Hover(hover) => {
                let text = hover.map(|h| hover_text(h.contents)).unwrap_or_default();
                if !text.is_empty() {
                    self.semantic.hover = Some(HoverInfo {
                        doc: id,
                        offset: pending.ticket.caret.unwrap_or(0),
                        text,
                    });
                }
            }
            // Handled above, before the document's own results.
            SemanticResponse::ExtensionAnswer(_) => {}
            // A macro's expansion, shown like hover at the caret (read
            // only; nothing is written to the file).
            SemanticResponse::Expansion(Some((name, text)))
                if matches!(pending.purpose, Purpose::Expansion) =>
            {
                let at = pending.ticket.caret.unwrap_or(0);
                let line = (self.documents.get(&id))
                    .map_or(0, |d| d.text.char_to_position(at).line as u32 + 1);
                if let Err(why) = self.open_expansion(id, line, &name, text) {
                    events.push(IdeEvent::Notice(Notice::Error(why)));
                }
            }
            SemanticResponse::Expansion(expansion) => match expansion {
                Some((name, text)) => {
                    self.semantic.hover = Some(HoverInfo {
                        doc: id,
                        offset: pending.ticket.caret.unwrap_or(0),
                        // rust-analyzer names it with its `!`.
                        text: format!(
                            "Expansion of `{}!`\n\n```rust\n{text}\n```",
                            name.trim_end_matches('!')
                        ),
                    });
                }
                None => events.push(IdeEvent::Notice(Notice::Info(
                    "No macro call at the caret to expand".into(),
                ))),
            },
            SemanticResponse::SignatureHelp(help) => {
                self.semantic.signature = help.and_then(|help| {
                    let count = help.signatures.len();
                    let active_index =
                        (help.active_signature.unwrap_or(0) as usize).min(count.saturating_sub(1));
                    let signature = help.signatures.into_iter().nth(active_index)?;
                    let active_param = signature.active_parameter.or(help.active_parameter);
                    let label = truncate(signature.label.clone());
                    let active = active_param
                        .and_then(|i| signature.parameters.as_ref()?.get(i as usize))
                        .and_then(|p| match &p.label {
                            ParameterLabel::Simple(s) => {
                                let byte = label.find(s.as_str())?;
                                let start = label[..byte].chars().count();
                                Some(start..start + s.chars().count())
                            }
                            ParameterLabel::LabelOffsets([s, e]) => {
                                // UTF-16 offsets into the label.
                                let to_char = |u: u32| {
                                    let mut units = 0u32;
                                    for (i, c) in label.chars().enumerate() {
                                        if units >= u {
                                            return Some(i);
                                        }
                                        units += c.len_utf16() as u32;
                                    }
                                    (units >= u).then(|| label.chars().count())
                                };
                                let (s, e) = (to_char(*s)?, to_char(*e)?);
                                (s <= e).then_some(s..e)
                            }
                        });
                    Some(SignatureInfo {
                        doc: id,
                        documentation: documentation_text(&signature.documentation),
                        label,
                        active,
                        overloads: (count > 1).then(|| format!("{}/{count}", active_index + 1)),
                    })
                });
            }
            SemanticResponse::Locations(locations) => {
                let (mut items, skipped) = self.location_items(locations);
                self.label_projects(&mut items);
                if skipped > 0 {
                    events.push(IdeEvent::Notice(Notice::Info(format!(
                        "{skipped} result(s) are documents of the language server, not files (such as decompiled library code), which Sorite does not open yet"
                    ))));
                }
                let (none, what) = match op {
                    SemanticOp::Definition => ("No definition found", "definitions"),
                    SemanticOp::Implementation => ("No implementations found", "implementations"),
                    SemanticOp::SwitchSourceHeader => {
                        ("No matching header or source file found", "files")
                    }
                    SemanticOp::DocumentLinks => ("No includes found", "includes"),
                    SemanticOp::IncomingCalls => ("No callers found", "callers"),
                    SemanticOp::OutgoingCalls => ("No calls found", "callees"),
                    SemanticOp::Supertypes => ("No supertypes found", "supertypes"),
                    SemanticOp::Subtypes => ("No subtypes found", "subtypes"),
                    _ => ("No references found", "references"),
                };
                let mut loading = self.loading_note(&pending.key, pending.asked);
                if kept {
                    let edited = "The file was edited while the search ran: places in it may have moved, so search again to be sure";
                    loading = Some(match loading {
                        Some(why) => format!("{why}. {edited}"),
                        None => edited.into(),
                    });
                }
                if matches!(
                    op,
                    SemanticOp::References
                        | SemanticOp::Implementation
                        | SemanticOp::IncomingCalls
                        | SemanticOp::OutgoingCalls
                        | SemanticOp::Subtypes
                ) && let Some(missing) = self.leaves_out_note(id)
                {
                    loading = Some(match loading {
                        Some(why) => format!("{why}. {missing}"),
                        None => missing,
                    });
                }
                if self.fanout_primary(tag, items.clone(), loading.clone()) {
                    // Merged with the answers of dependent projects; one
                    // implementation still navigates once all have come.
                    return;
                }
                match (op, items.len()) {
                    (_, 0) => events.push(IdeEvent::Notice(Notice::Info(match loading {
                        Some(why) => format!("{none}. {why}"),
                        None => none.into(),
                    }))),
                    (
                        SemanticOp::Definition
                        | SemanticOp::Implementation
                        | SemanticOp::SwitchSourceHeader,
                        1,
                    ) => {
                        let item = items.into_iter().next().expect("one");
                        self.go_to_path(&item.path, item.position, events);
                    }
                    _ => {
                        let context = self.context_notes(&items);
                        let mut projects: Vec<&Option<String>> =
                            items.iter().map(|i| &i.project).collect();
                        projects.sort();
                        projects.dedup();
                        let mut title = format!("{} {what}", items.len());
                        if projects.len() > 1 {
                            title.push_str(&format!(" in {} projects", projects.len()));
                        }
                        self.semantic.locations = Some(LocationList {
                            references: op != SemanticOp::Definition,
                            title,
                            items,
                            context,
                            partial: loading.into_iter().collect(),
                            // References name their query, so the
                            // cross-language group finds its list (P4-015).
                            query: if op == SemanticOp::References { tag } else { 0 },
                            ..Default::default()
                        });
                    }
                }
            }
            SemanticResponse::TextEdits(edits) => {
                let save_after = pending.purpose == Purpose::SaveAfter;
                if edits.is_empty() {
                    if !save_after {
                        events.push(IdeEvent::Notice(Notice::Info("Already formatted".into())));
                    }
                } else {
                    let proposal = EditProposal {
                        kind: Default::default(),
                        title: if op == SemanticOp::RangeFormatting {
                            "Format Selection"
                        } else {
                            "Format Document"
                        }
                        .into(),
                        source: ProposalSource::LanguageServer(pending.key.server_id.clone()),
                        explanation: String::new(),
                        evidence: Vec::new(),
                        resources: Vec::new(),
                        changes: vec![FileChange {
                            target: ChangeTarget::Document {
                                id,
                                revision: pending.ticket.revision,
                            },
                            edits: edits
                                .into_iter()
                                .map(|e| TextChange {
                                    range: ChangeRange::Utf16(
                                        to_utf16(e.range.start),
                                        to_utf16(e.range.end),
                                    ),
                                    new_text: e.new_text,
                                    expected: None,
                                })
                                .collect(),
                        }],
                    };
                    if let Err(err) = self.apply_local(&proposal) {
                        events.push(IdeEvent::Notice(Notice::Error(format!(
                            "Formatting was not applied: {err}"
                        ))));
                    }
                }
                if save_after {
                    self.save_after_format(id, events);
                }
            }
            SemanticResponse::PrepareRename(answer) => {
                let Some(doc) = self.documents.get(&id) else {
                    return;
                };
                let range = |r: lsp_types::Range| {
                    let s = doc.text.checked_utf16_to_char(to_utf16(r.start))?;
                    let e = doc.text.checked_utf16_to_char(to_utf16(r.end))?;
                    (s < e).then_some(s..e)
                };
                let target = match answer {
                    None => None,
                    Some(PrepareRenameResponse::Range(r)) => range(r).map(|r| {
                        let placeholder = doc.text.slice_to_string(r.clone());
                        (r, placeholder)
                    }),
                    Some(PrepareRenameResponse::RangeWithPlaceholder {
                        range: r,
                        placeholder,
                    }) => range(r).map(|r| (r, placeholder)),
                    Some(PrepareRenameResponse::DefaultBehavior { .. }) => {
                        let r = doc.text.word_range_at(doc.selection.head);
                        (!r.is_empty()).then(|| {
                            let placeholder = doc.text.slice_to_string(r.clone());
                            (r, placeholder)
                        })
                    }
                };
                match target {
                    Some((range, placeholder)) => {
                        self.semantic.rename = Some(RenameTarget {
                            doc: id,
                            range,
                            placeholder,
                        });
                    }
                    None => events.push(IdeEvent::Notice(Notice::Info(
                        "This symbol cannot be renamed".into(),
                    ))),
                }
            }
            SemanticResponse::WorkspaceEdit(edit)
                if matches!(pending.purpose, Purpose::Structural) =>
            {
                self.structural_answer(&pending.key.server_id, edit.as_ref(), events);
            }
            SemanticResponse::WorkspaceEdit(edit) => {
                let Some(edit) = edit else {
                    events.push(IdeEvent::Notice(Notice::Info("Nothing to rename".into())));
                    return;
                };
                match self.proposal_from_lsp(&pending.key.server_id, "Rename symbol", &edit) {
                    Ok(proposal)
                        if matches!(pending.purpose, Purpose::Rename { start, end }
                            if !self.renames(id, start..end, &proposal)) =>
                    {
                        events.push(IdeEvent::Notice(Notice::Error(format!(
                            "{} answered with changes that leave the chosen name as it is, so \
                             it would rename something else. Nothing was changed. Try again in \
                             a moment.",
                            pending.key.server_id
                        ))));
                    }
                    Ok(mut proposal) => {
                        proposal.explanation =
                            format!("Rename proposed by {}", pending.key.server_id);
                        if let Some(missing) = self.leaves_out_note(id) {
                            proposal.explanation.push_str(&format!(
                                ". {missing} and keep the old name. Search for it, and build for \
                                 every target framework, before you rely on this"
                            ));
                        }
                        events.push(IdeEvent::Review(Box::new(proposal)));
                    }
                    Err(conflict) => events.push(IdeEvent::Notice(Notice::Error(format!(
                        "The rename cannot be applied: {conflict}"
                    )))),
                }
            }
            SemanticResponse::CodeActions(actions) => {
                let scope = match pending.purpose {
                    Purpose::Actions(scope) => scope,
                    _ => ActionScope::All,
                };
                self.present_code_actions(id, pending.key.clone(), scope, actions, events);
            }
            SemanticResponse::CodeAction(action) => {
                self.semantic.code_actions = None;
                self.propose_code_action(&pending.key, *action, events);
            }
            SemanticResponse::Outline { symbols, truncated } => {
                let Some(doc) = self.documents.get(&id) else {
                    return;
                };
                let range = |r: lsp_types::Range| {
                    let s = doc.text.checked_utf16_to_char(to_utf16(r.start))?;
                    let e = doc.text.checked_utf16_to_char(to_utf16(r.end))?;
                    (s <= e).then_some(s..e)
                };
                let entries = symbols
                    .into_iter()
                    .filter_map(|s| {
                        let whole = range(s.range)?;
                        let name = range(s.selection).unwrap_or(whole.start..whole.start);
                        Some(OutlineEntry {
                            name: s.name,
                            detail: s.detail,
                            kind: s.kind,
                            range: whole,
                            selection: name,
                            depth: s.depth,
                        })
                    })
                    .collect();
                self.semantic.outline = Some(Outline {
                    doc: id,
                    revision: pending.ticket.revision,
                    entries,
                    truncated,
                });
            }
            SemanticResponse::Highlights(list) => {
                let Some(doc) = self.documents.get(&id) else {
                    return;
                };
                let ranges = list
                    .into_iter()
                    .filter_map(|o| {
                        let s = doc.text.checked_utf16_to_char(to_utf16(o.range.start))?;
                        let e = doc.text.checked_utf16_to_char(to_utf16(o.range.end))?;
                        (s < e).then_some((s..e, o.write))
                    })
                    .collect();
                self.semantic.occurrences = Some(Occurrences {
                    doc: id,
                    revision: pending.ticket.revision,
                    offset: pending.ticket.caret.unwrap_or_default(),
                    ranges,
                });
            }
            SemanticResponse::Lenses(raw) => {
                let runnable = self.client_lens_commands();
                let Some(doc) = self.documents.get(&id) else {
                    return;
                };
                let mut kept = Vec::new();
                let mut items = Vec::new();
                for lens in raw {
                    if let Some(item) = Self::lens_item(&doc.text, &lens, &runnable) {
                        items.push(item);
                        kept.push(lens);
                    }
                }
                self.semantic.lenses = Some(HeldLenses {
                    doc: id,
                    revision: pending.ticket.revision,
                    items,
                    raw: kept,
                    resolved: 0,
                });
                self.resolve_next_lens(id);
            }
            SemanticResponse::Lens(lens) => {
                let Purpose::Lens(index) = pending.purpose else {
                    return;
                };
                let runnable = self.client_lens_commands();
                let Some(doc) = self.documents.get(&id) else {
                    return;
                };
                let item = Self::lens_item(&doc.text, &lens, &runnable);
                if let Some(held) = self
                    .semantic
                    .lenses
                    .as_mut()
                    .filter(|l| l.doc == id && l.revision == pending.ticket.revision)
                    && index < held.raw.len()
                {
                    let mut lens = *lens;
                    // A lens that resolves to no command is not asked again.
                    lens.data = lens.command.is_some().then_some(lens.data).flatten();
                    held.raw[index] = lens;
                    if let Some(item) = item {
                        held.items[index] = item;
                    }
                }
                self.resolve_next_lens(id);
            }
            SemanticResponse::CallItems(items) => {
                let Purpose::Hierarchy(kind) = pending.purpose else {
                    return;
                };
                let Some(item) = items.into_iter().next() else {
                    events.push(IdeEvent::Notice(Notice::Info(
                        "No call hierarchy here".into(),
                    )));
                    events.push(IdeEvent::Changed);
                    return;
                };
                let request = if kind == Hierarchy::IncomingCalls {
                    SemanticRequest::IncomingCalls(Box::new(item))
                } else {
                    SemanticRequest::OutgoingCalls(Box::new(item))
                };
                if let Err(err) = self.send_semantic(id, request, Purpose::Plain) {
                    events.push(IdeEvent::Notice(Notice::Error(err)));
                }
            }
            // Flattened into a list above; a tree's levels never get here.
            SemanticResponse::CallEdges(_) => {}
            SemanticResponse::TypeItems(items) => {
                let Purpose::Hierarchy(kind) = pending.purpose else {
                    return;
                };
                let Some(item) = items.into_iter().next() else {
                    events.push(IdeEvent::Notice(Notice::Info(
                        "No type hierarchy here".into(),
                    )));
                    events.push(IdeEvent::Changed);
                    return;
                };
                let request = if kind == Hierarchy::Supertypes {
                    SemanticRequest::Supertypes(Box::new(item))
                } else {
                    SemanticRequest::Subtypes(Box::new(item))
                };
                if let Err(err) = self.send_semantic(id, request, Purpose::Plain) {
                    events.push(IdeEvent::Notice(Notice::Error(err)));
                }
            }
            SemanticResponse::Tokens { result_id, data } => {
                let (types, modifiers) =
                    self.services.token_legend(&pending.key).unwrap_or_default();
                self.semantic.tokens = Some(SemanticTokens {
                    doc: id,
                    revision: pending.ticket.revision,
                    generation: pending.ticket.generation,
                    result_id,
                    data,
                    types,
                    modifiers,
                });
            }
            SemanticResponse::TokenEdits { result_id, edits } => {
                let base = self
                    .semantic
                    .tokens
                    .as_mut()
                    .filter(|t| t.doc == id && t.generation == pending.ticket.generation);
                let Some(base) = base else {
                    self.retry_full_tokens(id);
                    return;
                };
                let mut data = std::mem::take(&mut base.data);
                match ide_languages::lsp::semantic::apply_token_edits(&mut data, edits) {
                    Ok(()) => {
                        base.data = data;
                        base.revision = pending.ticket.revision;
                        base.result_id = result_id;
                    }
                    Err(err) => {
                        log::debug!("semantic tokens delta refused: {err}");
                        self.retry_full_tokens(id);
                        return;
                    }
                }
            }
            SemanticResponse::SelectionRanges(chains) => {
                self.selection_server_answer(id, pending.ticket.revision, Some(chains));
            }
            SemanticResponse::Folds(folds) => {
                self.semantic.folds = Some(Folds {
                    doc: id,
                    revision: pending.ticket.revision,
                    folds,
                });
            }
            SemanticResponse::Hints(list) => {
                let Some(doc) = self.documents.get(&id) else {
                    return;
                };
                let range = self.semantic.hints_asked.take().unwrap_or(0..0);
                let hints = list
                    .into_iter()
                    .filter_map(|h| {
                        let offset = doc.text.checked_utf16_to_char(to_utf16(h.position))?;
                        Some(InlayHint {
                            offset,
                            label: h.label,
                            kind: h.kind,
                            pad_left: h.pad_left,
                            pad_right: h.pad_right,
                        })
                    })
                    .collect();
                self.semantic.hints = Some(InlayHints {
                    doc: id,
                    revision: pending.ticket.revision,
                    range,
                    hints,
                });
            }
            // Routed to `finish_symbols` before any document lookup.
            SemanticResponse::Symbols { .. } => {}
        }
        events.push(IdeEvent::Changed);
    }
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Tab stops of an inserted snippet in document offsets (`base` is where
/// the snippet text starts), with an exit stop at the final caret when the
/// snippet has none, bounded to `MAX_SNIPPET_FIELDS` stops.
fn snippet_session(
    fields: Vec<Vec<Range<usize>>>,
    caret: usize,
    base: usize,
) -> Vec<Vec<Range<usize>>> {
    if fields.is_empty() {
        return Vec::new();
    }
    let mut fields: Vec<Vec<Range<usize>>> = fields
        .into_iter()
        .take(ide_languages::lsp::semantic::MAX_SNIPPET_FIELDS)
        .map(|f| {
            f.into_iter()
                .map(|r| base + r.start..base + r.end)
                .collect()
        })
        .collect();
    let exit = base + caret..base + caret;
    if fields
        .last()
        .is_none_or(|last| last.as_slice() != [exit.clone()])
    {
        fields.push(vec![exit]);
    }
    fields
}

/// A finding's certainty after its unused-code trust (P4-017): an
/// unused-code finding in a file with dynamic constructs is heuristic.
pub(crate) fn trusted(
    certainty: Option<ide_languages::inspections::Certainty>,
    trust: Option<crate::session::unused_code::UnusedTrust>,
) -> (
    Option<ide_languages::inspections::Certainty>,
    Option<&'static str>,
) {
    match trust {
        Some(crate::session::unused_code::UnusedTrust::Dynamic(why)) => (
            Some(ide_languages::inspections::Certainty::Heuristic),
            Some(why),
        ),
        _ => (certainty, None),
    }
}

/// Whether `new` surely still has the word that `old` has at byte `at`: both
/// have the same number of words, and the one in its place is the same.
fn keeps_word(old: &str, at: usize, new: &str) -> bool {
    fn words(text: &str) -> impl Iterator<Item = &str> {
        text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .filter(|w| !w.is_empty())
    }
    let index = words(&old[..at]).count();
    words(old).count() == words(new).count()
        && words(old).nth(index).is_some()
        && words(old).nth(index) == words(new).nth(index)
}

#[cfg(test)]
mod rename_tests {
    use super::keeps_word;

    #[test]
    fn a_word_is_kept_only_when_its_place_shows_it() {
        let old = "class Prices {\n    int withVat(int net)";
        let at = old.find("withVat").unwrap();
        assert!(keeps_word(old, at, &old.replace("Prices", "withTax")));
        assert!(!keeps_word(old, at, &old.replace("withVat", "withTax")));
        // The same name elsewhere stays, the chosen one changes.
        let two = "withVat(1); withVat(net)";
        let second = two.rfind("withVat").unwrap();
        assert!(!keeps_word(two, second, "withVat(1); withTax(net)"));
        assert!(keeps_word(two, 0, "withVat(1); withTax(net)"));
        // Words were added (`{ a }` becomes `{ a: b }`): not sure, so no.
        assert!(!keeps_word("f({ a })", 4, "f({ a: b })"));
    }
}

#[cfg(test)]
mod markdown_tests {
    use super::markdown_to_text;

    #[test]
    fn thematic_breaks_become_one_blank_line() {
        let hover = "```rust\npub fn with_vat(net: u64) -> u64\n```\n\n---\n\nAdds VAT.\n\n* * *\n\n___\nMore.";
        assert_eq!(
            markdown_to_text(hover),
            "pub fn with_vat(net: u64) -> u64\n\nAdds VAT.\n\nMore."
        );
    }

    #[test]
    fn fenced_content_is_kept_as_written() {
        let hover = "```yaml\n---\nname: shop\n\n\nkind: `x`\n```\n---\nText.";
        assert_eq!(
            markdown_to_text(hover),
            "---\nname: shop\n\n\nkind: `x`\n\nText."
        );
    }

    #[test]
    fn short_dashes_and_lists_are_kept() {
        assert_eq!(
            markdown_to_text("a -- b\n- item\n**bold** `code`"),
            "a -- b\n- item\nbold code"
        );
    }
}
