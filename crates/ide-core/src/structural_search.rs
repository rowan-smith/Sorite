//! Structural search and replace (P4-019).
//!
//! **Syntactic**: a code-like pattern with `$name` placeholders, compiled
//! by `ide_languages::structural` to a Tree-sitter query and confirmed
//! against each candidate's tree. The search lists the files of a
//! [`SearchTarget`] (the same plans as Find in Files) and parses those of
//! the pattern's grammar on a worker thread. Results say they are
//! syntactic: the shape of the code, not what its names mean.
//!
//! **Semantic**: where the language server of the active file advertises
//! structural search and replace (`experimental.ssr`, rust-analyzer's
//! extension), the pattern goes to the server instead and its answer is
//! labelled semantic, with the server named.
//!
//! Replace goes through the reviewed transaction path: a syntactic
//! replace is a proposal of [`ChangeKind::Syntactic`] edits that each
//! carry the text they replace (a file changed since the search is
//! refused); a semantic one is the server's workspace edit, of
//! [`ChangeKind::Semantic`].
//!
//! **Saved queries** (kind-filtered symbol queries, implementations and
//! callers of a symbol, structural patterns) are kept with the search
//! history in the workspace's private session file.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;

use ide_languages::GrammarId;
use ide_languages::structural::{self, StructuralLimits};

use crate::Ide;
use crate::documents::DocumentId;
use crate::invalidations::Invalidation;
use crate::search_targets::SearchTarget;
use crate::transaction::{
    ChangeKind, ChangeRange, ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange,
};

/// Files a structural search reads.
pub const MAX_STRUCTURAL_FILES: usize = 50_000;
/// Matches kept over all files.
pub const MAX_STRUCTURAL_MATCHES: usize = 5_000;
/// Longest matched text kept for replacing; longer matches are listed but
/// not replaceable.
pub const MAX_REPLACEABLE_BYTES: usize = 64 * 1024;
/// Bytes read by one search, all files together.
const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;

/// What to look for.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct StructuralQuery {
    /// The grammar's name (`rust`, `typescript`, `c_sharp`, ...).
    pub language: String,
    pub pattern: String,
    /// The replacement template (`$name` inserts a capture).
    #[serde(default)]
    pub replacement: Option<String>,
}

/// Where a match came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchOrigin {
    /// The syntax tree: the shape of the code.
    Syntactic,
    /// A language server's structural search, by meaning.
    Semantic { server: String },
}

impl MatchOrigin {
    pub fn label(&self) -> String {
        match self {
            MatchOrigin::Syntactic => "by syntax".into(),
            MatchOrigin::Semantic { server } => format!("by meaning, {server}"),
        }
    }
}

/// One structural match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuralHit {
    pub path: PathBuf,
    /// Zero-based first line and char column of the match.
    pub line: usize,
    pub column: usize,
    /// The first line of the match, trimmed to 400 chars.
    pub preview: String,
    /// The match as chars in its file, and its text (empty when longer
    /// than [`MAX_REPLACEABLE_BYTES`]).
    pub chars: Range<usize>,
    pub text: String,
    /// Each placeholder's text (trimmed to 200 chars).
    pub captures: Vec<(String, String)>,
    /// The expanded replacement, when the query has one and the match is
    /// replaceable (not inside another match).
    pub replacement: Option<String>,
    pub origin: MatchOrigin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StructuralState {
    Running,
    Done,
    Failed(String),
}

/// The current structural search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuralResults {
    pub query: StructuralQuery,
    pub target: SearchTarget,
    pub state: StructuralState,
    pub hits: Vec<StructuralHit>,
    pub files_searched: usize,
    /// Files of the grammar that were too large or not read in time.
    pub files_skipped: usize,
    pub truncated: Option<String>,
    /// The compiled Tree-sitter query (syntactic searches).
    pub query_source: Option<String>,
    /// Who answered: syntax, or a language server.
    pub origin: MatchOrigin,
}

/// A saved query, run from the Search window.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SavedQueryKind {
    /// Workspace symbols matching `query`, only of these kinds (LSP kind
    /// labels such as `class`, `interface`, `function`).
    Symbols { query: String, kinds: Vec<String> },
    /// Implementations of the symbol at a place (by its language server).
    Implementations {
        symbol: String,
        path: PathBuf,
        line: usize,
        column: usize,
    },
    /// Callers of the symbol at a place (call hierarchy).
    Callers {
        symbol: String,
        path: PathBuf,
        line: usize,
        column: usize,
    },
    /// A structural pattern.
    Structural { query: StructuralQuery },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SavedQuery {
    pub name: String,
    #[serde(flatten)]
    pub kind: SavedQueryKind,
}

type Answer = Result<ScanAnswer, String>;

#[derive(Debug)]
struct ScanAnswer {
    hits: Vec<StructuralHit>,
    files_searched: usize,
    files_skipped: usize,
    truncated: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct StructuralSearchState {
    results: Option<StructuralResults>,
    job: Option<(Receiver<Answer>, Arc<AtomicBool>)>,
    /// A server request in flight: whether it replaces.
    pub(crate) semantic: Option<bool>,
}

/// The grammars structural search supports, by name.
pub fn structural_languages() -> Vec<&'static str> {
    structural::grammars().map(GrammarId::name).collect()
}

impl Ide {
    /// Start a syntactic structural search of `target`. Replaces a
    /// running one.
    pub fn start_structural_search(
        &mut self,
        query: &StructuralQuery,
        target: &SearchTarget,
    ) -> Result<(), String> {
        let grammar = GrammarId::from_name(&query.language)
            .ok_or_else(|| format!("No grammar named {}", query.language))?;
        let pattern = structural::compile(grammar, &query.pattern).map_err(|e| e.to_string())?;
        if let Some(template) = &query.replacement {
            pattern
                .check_template(template)
                .map_err(|e| e.to_string())?;
        }
        if self.roots().is_empty() {
            return Err("Open a folder first".into());
        }
        self.cancel_structural_search();
        let cancel = Arc::new(AtomicBool::new(false));
        let listing = self.plan_listing_job(
            target,
            crate::search::SearchLimits {
                max_files: MAX_STRUCTURAL_FILES,
                ..crate::search::SearchLimits::default()
            },
            Arc::clone(&cancel),
        )?;
        let extensions: Vec<String> =
            crate::indexing::declarations::grammar_extensions(self.languages())
                .into_iter()
                .filter(|(_, g)| *g == grammar)
                .map(|(e, _)| e)
                .collect();
        let open: HashMap<PathBuf, String> = self
            .documents
            .values()
            .filter(|d| d.is_dirty())
            .map(|d| (d.path.clone(), d.text.text()))
            .collect();
        let query_source = pattern.query_source.clone();
        let template = query.replacement.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = Arc::clone(&self.waker);
        let stop = Arc::clone(&cancel);
        std::thread::Builder::new()
            .name("structural-search".into())
            .spawn(move || {
                let answer = match listing.run() {
                    crate::search::SearchOutput::Files(files, truncated, _) => Ok(scan(
                        &pattern,
                        template.as_deref(),
                        &files,
                        &extensions,
                        &open,
                        truncated,
                        &stop,
                    )),
                    crate::search::SearchOutput::Text(_) => Err("the listing failed".into()),
                };
                let _ = tx.send(answer);
                waker();
            })
            .map_err(|e| format!("could not start the search: {e}"))?;
        self.semantic.structural.job = Some((rx, cancel));
        self.semantic.structural.results = Some(StructuralResults {
            query: query.clone(),
            target: target.clone(),
            state: StructuralState::Running,
            hits: Vec::new(),
            files_searched: 0,
            files_skipped: 0,
            truncated: None,
            query_source: Some(query_source),
            origin: MatchOrigin::Syntactic,
        });
        self.remember_structural(query);
        self.mark(Invalidation::Search);
        Ok(())
    }

    /// Stop the running structural search (its results are dropped).
    pub fn cancel_structural_search(&mut self) {
        if let Some((_, cancel)) = self.semantic.structural.job.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.semantic.structural.semantic = None;
        if self
            .semantic
            .structural
            .results
            .as_ref()
            .is_some_and(|r| r.state == StructuralState::Running)
        {
            self.semantic.structural.results = None;
        }
        self.mark(Invalidation::Search);
    }

    pub fn structural_results(&self) -> Option<&StructuralResults> {
        self.semantic.structural.results.as_ref()
    }

    pub fn clear_structural_results(&mut self) {
        self.cancel_structural_search();
        self.semantic.structural.results = None;
    }

    /// Collect a finished search (from [`Ide::poll`]).
    pub(crate) fn structural_tick(&mut self) -> bool {
        let Some((rx, _)) = &self.semantic.structural.job else {
            return false;
        };
        let Ok(answer) = rx.try_recv() else {
            return false;
        };
        self.semantic.structural.job = None;
        if let Some(results) = &mut self.semantic.structural.results {
            match answer {
                Ok(a) => {
                    results.hits = a.hits;
                    results.files_searched = a.files_searched;
                    results.files_skipped = a.files_skipped;
                    results.truncated = a.truncated;
                    results.state = StructuralState::Done;
                }
                Err(e) => results.state = StructuralState::Failed(e),
            }
        }
        self.mark(Invalidation::Search);
        true
    }

    /// A reviewable proposal replacing every replaceable match of the
    /// finished syntactic search with its expanded template.
    pub fn structural_replace_proposal(&self) -> Result<EditProposal, String> {
        let results = self
            .structural_results()
            .filter(|r| r.state == StructuralState::Done)
            .ok_or("search first")?;
        if results.origin != MatchOrigin::Syntactic {
            return Err("a language server's matches are replaced by the server".into());
        }
        let template = results
            .query
            .replacement
            .as_ref()
            .ok_or("type a replacement first")?;
        let mut changes: Vec<FileChange> = Vec::new();
        for hit in &results.hits {
            let Some(new_text) = &hit.replacement else {
                continue;
            };
            if hit.text.is_empty() || self.source_origin(&hit.path).read_only() {
                continue;
            }
            let edit = TextChange {
                range: ChangeRange::Chars(hit.chars.clone()),
                new_text: new_text.clone(),
                expected: Some(hit.text.clone()),
            };
            let target = match self.documents.values().find(|d| d.path == hit.path) {
                Some(doc) => ChangeTarget::Document {
                    id: doc.id,
                    revision: doc.revision(),
                },
                None => ChangeTarget::File {
                    path: hit.path.clone(),
                    version: None,
                },
            };
            match changes.iter_mut().find(|c| c.target == target) {
                Some(change) => change.edits.push(edit),
                None => changes.push(FileChange {
                    target,
                    edits: vec![edit],
                }),
            }
        }
        if changes.is_empty() {
            return Err("Nothing to replace".into());
        }
        let edits: usize = changes.iter().map(|c| c.edits.len()).sum();
        Ok(EditProposal {
            kind: ChangeKind::Syntactic,
            title: format!("Replace `{}` with `{template}`", results.query.pattern),
            source: ProposalSource::User,
            explanation: format!(
                "{edits} structural {} in {} files (matched by syntax, not by meaning)",
                if edits == 1 { "match" } else { "matches" },
                changes.len()
            ),
            evidence: Vec::new(),
            resources: Vec::new(),
            changes,
        })
    }

    /// Whether the language server of `doc` offers structural search by
    /// meaning.
    pub fn semantic_structural_available(&self, doc: DocumentId) -> bool {
        self.semantic_target(
            doc,
            ide_languages::lsp::semantic::SemanticOp::StructuralReplace,
        )
        .is_ok()
    }

    /// Ask the language server of `doc` for structural matches (no
    /// replacement) or a structural replace (proposed for review).
    pub fn semantic_structural(
        &mut self,
        doc: DocumentId,
        query: &StructuralQuery,
    ) -> Result<(), String> {
        let pattern = query.pattern.trim();
        if pattern.is_empty() {
            return Err("the pattern is empty".into());
        }
        if pattern.len() > structural::MAX_PATTERN_BYTES {
            return Err("the pattern is too long".into());
        }
        self.refuse_unapplied_context(doc, "search by meaning")?;
        // Without a replacement, each match is "replaced" by itself and
        // the edit's places are the matches.
        let replace = query.replacement.is_some();
        let template = query.replacement.as_deref().unwrap_or(pattern);
        self.cancel_structural_search();
        self.send_structural(doc, format!("{pattern} ==>> {template}"), replace)?;
        self.semantic.structural.semantic = Some(replace);
        self.semantic.structural.results = Some(StructuralResults {
            query: query.clone(),
            target: SearchTarget::Workspace,
            state: StructuralState::Running,
            hits: Vec::new(),
            files_searched: 0,
            files_skipped: 0,
            truncated: None,
            query_source: None,
            origin: MatchOrigin::Semantic {
                server: String::new(),
            },
        });
        self.remember_structural(query);
        self.mark(Invalidation::Search);
        Ok(())
    }

    /// The server's answer to [`Ide::semantic_structural`]: matches as
    /// results, or the replace proposed for review.
    pub(crate) fn structural_answer(
        &mut self,
        server: &str,
        edit: Option<&ide_languages::lsp::lsp_types::WorkspaceEdit>,
        events: &mut Vec<crate::IdeEvent>,
    ) {
        let Some(replace) = self.semantic.structural.semantic.take() else {
            return;
        };
        let origin = MatchOrigin::Semantic {
            server: server.to_owned(),
        };
        let proposal = match edit.map(|e| self.proposal_from_lsp(server, "Structural replace", e)) {
            None => Ok(None),
            Some(Ok(p)) => Ok(Some(p)),
            Some(Err(conflict)) => Err(conflict.to_string()),
        };
        let (state, hits) = match proposal {
            Err(e) => (StructuralState::Failed(e), Vec::new()),
            Ok(None) => (StructuralState::Done, Vec::new()),
            Ok(Some(mut proposal)) => {
                let mut hits = self.semantic_hits(&proposal, server);
                if !replace {
                    // A search rewrites each match as itself (the server
                    // may spell paths differently): only the places count.
                    for hit in &mut hits {
                        hit.replacement = None;
                    }
                }
                if replace {
                    proposal.kind = ChangeKind::Semantic;
                    proposal.explanation =
                        format!("Structural replace by {server} (matched by meaning)");
                    events.push(crate::IdeEvent::Review(Box::new(proposal)));
                }
                (StructuralState::Done, hits)
            }
        };
        if let Some(results) = &mut self.semantic.structural.results {
            results.origin = origin;
            results.state = state;
            results.files_searched = hits
                .iter()
                .map(|h| &h.path)
                .collect::<std::collections::HashSet<_>>()
                .len();
            results.hits = hits;
        }
        self.mark(Invalidation::Search);
    }

    /// The places of a server's edits, as results.
    fn semantic_hits(&self, proposal: &EditProposal, server: &str) -> Vec<StructuralHit> {
        let mut hits = Vec::new();
        for change in &proposal.changes {
            let (path, text) = match &change.target {
                ChangeTarget::Document { id, .. } => match self.documents.get(id) {
                    Some(d) => (
                        d.path.clone(),
                        ide_text::Document::from_text(&d.text.text()),
                    ),
                    None => continue,
                },
                ChangeTarget::File { path, .. } => {
                    match self.documents.values().find(|d| &d.path == path) {
                        Some(d) => (path.clone(), ide_text::Document::from_text(&d.text.text())),
                        None => match crate::fsio::read_bounded(
                            path,
                            StructuralLimits::default().max_bytes,
                        ) {
                            Ok((bytes, _)) => match String::from_utf8(bytes) {
                                Ok(t) => (path.clone(), ide_text::Document::from_text(&t)),
                                Err(_) => continue,
                            },
                            Err(_) => continue,
                        },
                    }
                }
                ChangeTarget::NewFile { .. } => continue,
            };
            let len = text.len_chars();
            for edit in &change.edits {
                if hits.len() >= MAX_STRUCTURAL_MATCHES {
                    return hits;
                }
                let chars = match &edit.range {
                    ChangeRange::Chars(r) => r.clone(),
                    ChangeRange::Utf16(start, end) => {
                        text.utf16_to_char(*start)..text.utf16_to_char(*end)
                    }
                    ChangeRange::LineColumns { line, columns } => {
                        let at = text.line_to_char((*line).min(text.len_lines().saturating_sub(1)));
                        at + columns.start..at + columns.end
                    }
                };
                let chars = chars.start.min(len)..chars.end.min(len);
                let at = text.char_to_position(chars.start);
                let line_start = text.line_to_char(at.line);
                let line_end = if at.line + 1 < text.len_lines() {
                    text.line_to_char(at.line + 1)
                } else {
                    len
                };
                let preview: String = text
                    .slice_to_string(line_start..line_end)
                    .trim_end()
                    .chars()
                    .take(400)
                    .collect();
                let matched = text.slice_to_string(chars.clone());
                hits.push(StructuralHit {
                    path: path.clone(),
                    line: at.line,
                    column: at.column,
                    preview,
                    replacement: (edit.new_text != matched).then(|| edit.new_text.clone()),
                    text: matched,
                    chars,
                    captures: Vec::new(),
                    origin: MatchOrigin::Semantic {
                        server: server.to_owned(),
                    },
                });
            }
        }
        hits.sort_by(|a, b| (&a.path, a.line, a.column).cmp(&(&b.path, b.line, b.column)));
        hits
    }

    // ---- saved queries -------------------------------------------------

    /// Queries saved in this workspace.
    pub fn saved_queries(&mut self) -> Vec<SavedQuery> {
        self.search_memory().queries
    }

    /// Save (or replace by name) a query.
    pub fn save_query(&mut self, query: SavedQuery) -> Result<(), String> {
        let name = query.name.trim().to_owned();
        if name.is_empty() || name.len() > crate::workspace_session::MAX_SET_NAME {
            return Err("A saved query needs a short name".into());
        }
        if let SavedQueryKind::Structural { query: q } = &query.kind {
            let grammar = GrammarId::from_name(&q.language)
                .ok_or_else(|| format!("No grammar named {}", q.language))?;
            structural::compile(grammar, &q.pattern).map_err(|e| e.to_string())?;
        }
        let query = SavedQuery { name, ..query };
        self.save_query_entry(query)
    }

    /// The symbol at `doc`'s caret, as a place a saved query can name.
    pub fn symbol_at_caret(&self, doc: DocumentId) -> Option<(String, PathBuf, usize, usize)> {
        let d = self.document(doc)?;
        let caret = d.selection.head;
        let text = d.text.text();
        let byte = text
            .char_indices()
            .nth(caret)
            .map_or(text.len(), |(b, _)| b);
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let start = text[..byte]
            .char_indices()
            .rev()
            .take_while(|(_, c)| is_word(*c))
            .last()
            .map_or(byte, |(b, _)| b);
        let end = text[byte..]
            .char_indices()
            .find(|(_, c)| !is_word(*c))
            .map_or(text.len(), |(b, _)| byte + b);
        if start == end {
            return None;
        }
        let at = d.text.char_to_position(text[..start].chars().count());
        Some((
            text[start..end].to_owned(),
            d.path.clone(),
            at.line,
            at.column,
        ))
    }

    /// Run a saved query: symbols, implementations and callers go to their
    /// usual views (Search Everywhere's symbol list, the navigation list,
    /// the Hierarchy view); structural patterns search the workspace.
    pub fn run_saved_query(&mut self, query: &SavedQuery) -> Result<(), String> {
        match &query.kind {
            SavedQueryKind::Symbols { query, kinds } => {
                self.request_symbols_of_kinds(query, kinds).map(|_| ())
            }
            SavedQueryKind::Structural { query } => {
                self.start_structural_search(query, &SearchTarget::Workspace)
            }
            SavedQueryKind::Implementations {
                symbol,
                path,
                line,
                column,
            }
            | SavedQueryKind::Callers {
                symbol,
                path,
                line,
                column,
            } => {
                let doc = self.open_file(path).map_err(|e| e.to_string())?;
                let d = self.document(doc).ok_or("the file could not be opened")?;
                let start = d
                    .text
                    .position_to_char(ide_text::TextPosition::new(*line, *column));
                let end = start + symbol.chars().count();
                if end > d.text.len_chars() || d.text.slice_to_string(start..end) != *symbol {
                    return Err(format!(
                        "{symbol} is no longer at the saved place; save the query again"
                    ));
                }
                self.set_selection(doc, ide_text::Selection::caret(start));
                match &query.kind {
                    SavedQueryKind::Implementations { .. } => self.go_to_implementations(doc),
                    _ => self.open_hierarchy(doc, crate::semantics::Hierarchy::IncomingCalls),
                }
            }
        }
    }
}

/// The worker's part: parse the files of the grammar and match.
fn scan(
    pattern: &structural::Pattern,
    template: Option<&str>,
    files: &[PathBuf],
    extensions: &[String],
    open: &HashMap<PathBuf, String>,
    listing_truncated: Option<String>,
    stop: &AtomicBool,
) -> ScanAnswer {
    let limits = StructuralLimits::default();
    let mut answer = ScanAnswer {
        hits: Vec::new(),
        files_searched: 0,
        files_skipped: 0,
        truncated: listing_truncated,
    };
    let mut bytes = 0u64;
    for path in files {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        if !ext.is_some_and(|e| extensions.contains(&e)) {
            continue;
        }
        let text = match open.get(path) {
            Some(t) => t.clone(),
            None => match crate::fsio::read_bounded(path, limits.max_bytes) {
                Ok((b, _)) => match String::from_utf8(b) {
                    Ok(t) => t,
                    Err(_) => continue,
                },
                Err(_) => {
                    answer.files_skipped += 1;
                    continue;
                }
            },
        };
        bytes += text.len() as u64;
        if bytes > MAX_TOTAL_BYTES {
            answer.truncated = Some("stopped after reading 512 MiB".into());
            break;
        }
        answer.files_searched += 1;
        let Some(matches) = pattern.find(&text, &limits) else {
            answer.files_skipped += 1;
            continue;
        };
        let replaceable: Vec<Range<usize>> = structural::outermost(&matches)
            .into_iter()
            .map(|m| m.range.clone())
            .collect();
        // Char offsets, counted forward once per file.
        let mut positions: Vec<usize> = matches
            .iter()
            .flat_map(|m| [m.range.start, m.range.end])
            .collect();
        positions.sort_unstable();
        positions.dedup();
        let mut chars_at: HashMap<usize, (usize, usize, usize)> = HashMap::new();
        let (mut char_count, mut line, mut column, mut at) = (0usize, 0usize, 0usize, 0usize);
        for p in positions {
            for c in text[at..p].chars() {
                char_count += 1;
                if c == '\n' {
                    line += 1;
                    column = 0;
                } else {
                    column += 1;
                }
            }
            at = p;
            chars_at.insert(p, (char_count, line, column));
        }
        for m in &matches {
            if answer.hits.len() >= MAX_STRUCTURAL_MATCHES {
                answer.truncated = Some(format!("stopped after {MAX_STRUCTURAL_MATCHES} matches"));
                return answer;
            }
            let (start, line, column) = chars_at[&m.range.start];
            let (end, _, _) = chars_at[&m.range.end];
            let matched = &text[m.range.clone()];
            let line_start = text[..m.range.start].rfind('\n').map_or(0, |i| i + 1);
            let line_end = text[m.range.start..]
                .find('\n')
                .map_or(text.len(), |i| m.range.start + i);
            let fits = matched.len() <= MAX_REPLACEABLE_BYTES;
            answer.hits.push(StructuralHit {
                path: path.clone(),
                line,
                column,
                preview: text[line_start..line_end].chars().take(400).collect(),
                chars: start..end,
                text: if fits {
                    matched.to_owned()
                } else {
                    String::new()
                },
                captures: m
                    .captures
                    .iter()
                    .map(|(n, r)| (n.clone(), text[r.clone()].chars().take(200).collect()))
                    .collect(),
                replacement: template
                    .filter(|_| fits && replaceable.contains(&m.range))
                    .map(|t| structural::expand(t, &text, m)),
                origin: MatchOrigin::Syntactic,
            });
        }
    }
    answer
}
