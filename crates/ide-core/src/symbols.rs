//! Workspace symbol navigation (`#` in quick open).
//!
//! One query goes to every **running** language server of the workspace
//! (`workspace/symbol`); nothing is started for it, so symbol search
//! reuses the servers' own indexes and stays lazy. Answers stream in per
//! server and are merged as they arrive. A new query, closing the
//! workspace, a permission change or a server restart makes outstanding
//! answers stale: they are cancelled or dropped, never shown.
//!
//! Results in files outside every root (a dependency the server indexed)
//! are kept and marked `external`; results that are not files are counted
//! and left out.
//!
//! The symbol index (P4-006, [`crate::indexing::declarations`]) answers
//! too, on a worker, so a search finds declarations before any server
//! runs. Its results are **approximate** (from syntax) and say so in
//! [`SymbolItem::confidence`]; when a server reports the same name in the
//! same file within [`SAME_PLACE_LINES`] lines, the server's result
//! replaces the approximate one.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crossbeam_channel::{Receiver, bounded};
pub use ide_contracts::Confidence;

use ide_languages::lsp::semantic::{SemanticOp, SemanticRequest, SemanticResponse};
use ide_languages::lsp::{ServiceKey, ServiceState, path_to_uri, uri_to_path};
use ide_text::Utf16Position;

use super::{Ide, IdeEvent};

/// Most results kept for one query, over all servers.
pub const MAX_SYMBOL_RESULTS: usize = 5_000;

/// A server result and an approximate one with the same name in the same
/// file at most this many lines apart are the same symbol (servers may
/// report the start of a declaration's attributes or comments).
pub const SAME_PLACE_LINES: u32 = 3;

/// The `server` of results from the symbol index.
pub const SYNTAX_SOURCE: &str = "syntax";

/// Which symbols a search lists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SymbolScope {
    #[default]
    All,
    /// Classes, structs, enums, interfaces and type aliases.
    Types,
}

/// Whether a symbol kind label names a type.
pub fn is_type_kind(kind: &str) -> bool {
    matches!(kind, "class" | "struct" | "enum" | "interface" | "type")
}

/// One symbol result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolItem {
    pub name: String,
    /// LSP symbol kind label (`function`, `struct`, ...).
    pub kind: &'static str,
    pub container: Option<String>,
    pub path: PathBuf,
    /// Start of the symbol; `None` when the server gave only its file.
    pub position: Option<Utf16Position>,
    /// The file is outside every root (a dependency or the standard
    /// library the server indexed).
    pub external: bool,
    /// The server that found it ([`SYNTAX_SOURCE`] for the symbol index).
    pub server: String,
    /// How sure the result is: `Derived` for a language server's answer,
    /// `Approximate` for one from syntax. Lists show the class.
    pub confidence: Confidence,
}

impl SymbolItem {
    /// From syntax, not resolved by a language server.
    pub fn is_approximate(&self) -> bool {
        self.confidence == Confidence::Approximate
    }
}

/// The current symbol query and what has arrived so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SymbolSearch {
    pub query: String,
    /// Bumped per query, so a view can tell answers apart.
    pub generation: u64,
    pub items: Vec<SymbolItem>,
    /// Servers still answering.
    pub pending: usize,
    /// Servers asked.
    pub servers: usize,
    /// A server or the overall limit cut the list short.
    pub truncated: bool,
    /// Results that were not files.
    pub skipped: usize,
    /// Per-server failures (`server: message`).
    pub errors: Vec<String>,
    pub scope: SymbolScope,
    /// The symbol index is still looking.
    pub index_pending: bool,
    /// The symbol index answered (its results may be none).
    pub index_used: bool,
}

impl SymbolSearch {
    /// Results from syntax (not confirmed by a server).
    pub fn approximate(&self) -> usize {
        self.items.iter().filter(|i| i.is_approximate()).count()
    }
}

/// A symbol index lookup running on a worker.
#[derive(Debug)]
struct Lookup {
    generation: u64,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<crate::indexing::declarations::DeclarationHits, String>>,
}

#[derive(Debug, Default)]
pub(crate) struct SymbolState {
    search: Option<SymbolSearch>,
    /// tag -> (service, service generation)
    outstanding: HashMap<u64, (ServiceKey, u64)>,
    epoch: u64,
    generation: u64,
    lookup: Option<Lookup>,
    references: Option<ReferenceSearch>,
    reference_job: Option<ReferenceJob>,
    reference_generation: u64,
}

/// Most reference results kept for one name.
pub const MAX_REFERENCE_RESULTS: usize = 5_000;

/// One place that may refer to a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceItem {
    pub path: PathBuf,
    /// Zero-based line.
    pub line: u32,
    /// Zero-based column: UTF-16 for provider facts, characters for
    /// textual candidates (they agree outside astral characters).
    pub character: u32,
    /// The line, for display (textual candidates only).
    pub preview: Option<String>,
    /// `Authoritative` or `Derived` for a provider's exported reference;
    /// `Textual` for an occurrence of the name, which may be a comment, a
    /// string or another symbol of the same name.
    pub confidence: Confidence,
    /// The exporting provider, or `text`.
    pub source: String,
}

/// References to a name, from the index: provider exports where a
/// provider gave them, otherwise candidate occurrences labelled textual.
/// Live answers stay with Find References ([`crate::semantics`]), which
/// asks the language server at a position.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReferenceSearch {
    pub name: String,
    pub generation: u64,
    pub items: Vec<ReferenceItem>,
    pub pending: bool,
    pub truncated: bool,
    /// Provider facts left out as stale.
    pub stale: usize,
    pub error: Option<String>,
}

/// The references found, whether the textual part was cut short, and the
/// number of stale facts left out.
type ReferencesAnswer = Result<(Vec<ReferenceItem>, bool, usize), String>;

#[derive(Debug)]
struct ReferenceJob {
    generation: u64,
    cancel: Arc<AtomicBool>,
    rx: Receiver<ReferencesAnswer>,
}

fn kind_label(kind: ide_languages::lsp::lsp_types::SymbolKind) -> &'static str {
    use ide_languages::lsp::lsp_types::SymbolKind as K;
    match kind {
        K::FILE => "file",
        K::MODULE | K::NAMESPACE | K::PACKAGE => "module",
        K::CLASS => "class",
        K::METHOD => "method",
        K::PROPERTY | K::FIELD => "field",
        K::CONSTRUCTOR => "constructor",
        K::ENUM => "enum",
        K::INTERFACE => "interface",
        K::FUNCTION => "function",
        K::VARIABLE => "variable",
        K::CONSTANT => "constant",
        K::STRUCT => "struct",
        K::ENUM_MEMBER => "variant",
        K::TYPE_PARAMETER => "type parameter",
        K::EVENT => "event",
        K::OPERATOR => "operator",
        _ => "symbol",
    }
}

impl Ide {
    /// Ask every running language server of the workspace for symbols
    /// matching `query`. Replaces (and cancels) the previous query. Returns
    /// the query's generation; results arrive through [`Ide::poll`] as
    /// [`IdeEvent::Changed`].
    pub fn request_workspace_symbols(&mut self, query: &str) -> Result<u64, String> {
        self.request_symbols(query, SymbolScope::All)
    }

    /// As [`Ide::request_workspace_symbols`], for `scope`. The symbol index
    /// (when on) answers too, on a worker, with approximate results.
    pub fn request_symbols(&mut self, query: &str, scope: SymbolScope) -> Result<u64, String> {
        self.mark(crate::invalidations::Invalidation::Search);
        self.cancel_workspace_symbols();
        if self.roots.is_empty() {
            return Err("Open a folder first".into());
        }
        self.symbols.generation += 1;
        let generation = self.symbols.generation;
        self.symbols.epoch = self.permission_epoch;
        let request = SemanticRequest::WorkspaceSymbols {
            query: query.to_owned(),
        };
        let keys: Vec<ServiceKey> = self
            .services
            .statuses()
            .into_iter()
            .filter(|s| s.state == ServiceState::Running)
            .map(|s| s.key)
            .filter(|key| self.services.supports(key, SemanticOp::WorkspaceSymbols))
            .collect();
        let mut search = SymbolSearch {
            query: query.to_owned(),
            generation,
            scope,
            ..SymbolSearch::default()
        };
        if let Some(lookup) = self.declaration_lookup(query, scope == SymbolScope::Types) {
            let cancel = Arc::new(AtomicBool::new(false));
            let (tx, rx) = bounded(1);
            let waker = Arc::clone(&self.waker);
            let stop = Arc::clone(&cancel);
            let spawned = std::thread::Builder::new()
                .name("symbol-index-lookup".into())
                .spawn(move || {
                    let _ = tx.send(lookup.run(&stop));
                    waker();
                });
            if spawned.is_ok() {
                search.index_pending = true;
                self.symbols.lookup = Some(Lookup {
                    generation,
                    cancel,
                    rx,
                });
            }
        }
        for key in keys {
            let Some(uri) = path_to_uri(&key.root) else {
                continue;
            };
            self.next_tag += 1;
            let tag = self.next_tag;
            match self.services.request(&key, &uri, &request, tag) {
                Ok(service_generation) => {
                    self.symbols
                        .outstanding
                        .insert(tag, (key, service_generation));
                    search.servers += 1;
                }
                Err(err) => search.errors.push(format!("{}: {err}", key.server_id)),
            }
        }
        search.pending = search.servers;
        if search.servers == 0 && search.errors.is_empty() && !search.index_pending {
            search
                .errors
                .push("No running language server offers workspace symbols. Open a file of the language first.".into());
        }
        self.symbols.search = Some(search);
        Ok(generation)
    }

    /// Stop the current symbol query; what arrived stays.
    pub fn cancel_workspace_symbols(&mut self) {
        self.mark(crate::invalidations::Invalidation::Search);
        if let Some(lookup) = self.symbols.lookup.take() {
            lookup.cancel.store(true, Ordering::Relaxed);
        }
        if let Some(search) = &mut self.symbols.search {
            search.index_pending = false;
        }
        for (tag, (key, _)) in std::mem::take(&mut self.symbols.outstanding) {
            self.services.cancel(&key, tag);
        }
        if let Some(search) = &mut self.symbols.search {
            search.pending = 0;
        }
    }

    /// Forget the query and its results (the view closed).
    pub fn clear_workspace_symbols(&mut self) {
        self.mark(crate::invalidations::Invalidation::Search);
        self.cancel_workspace_symbols();
        self.symbols.search = None;
    }

    /// The current query and its results so far.
    pub fn workspace_symbols(&self) -> Option<&SymbolSearch> {
        self.symbols.search.as_ref()
    }

    /// Go to result `index` of query `generation` (a page may hold an
    /// older list): opens the file if needed, caret on the symbol.
    pub fn open_workspace_symbol(
        &mut self,
        generation: u64,
        index: usize,
    ) -> Result<Vec<IdeEvent>, String> {
        let item = self
            .symbols
            .search
            .as_ref()
            .filter(|s| s.generation == generation)
            .ok_or("the symbol list changed; search again")?
            .items
            .get(index)
            .cloned()
            .ok_or("no such symbol")?;
        let mut events = Vec::new();
        let position = item.position.unwrap_or(Utf16Position {
            line: 0,
            character: 0,
        });
        self.go_to_path(&item.path, position, &mut events);
        Ok(events)
    }

    /// Take the symbol index's answer when it is there. Bounded: one
    /// channel read and a merge of at most [`MAX_SYMBOL_RESULTS`] items.
    pub(crate) fn symbols_tick(&mut self, events: &mut Vec<IdeEvent>) {
        self.references_tick(events);
        let Some(lookup) = &self.symbols.lookup else {
            return;
        };
        let answer = match lookup.rx.try_recv() {
            Ok(answer) => answer,
            Err(crossbeam_channel::TryRecvError::Empty) => return,
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                Err("the lookup stopped".to_owned())
            }
        };
        let generation = lookup.generation;
        self.symbols.lookup = None;
        self.mark(crate::invalidations::Invalidation::Search);
        if self.symbols.epoch != self.permission_epoch {
            self.clear_workspace_symbols();
            events.push(IdeEvent::Changed);
            return;
        }
        let Some(search) = self
            .symbols
            .search
            .as_mut()
            .filter(|s| s.generation == generation)
        else {
            return;
        };
        search.index_pending = false;
        search.index_used = true;
        match answer {
            Ok(hits) => {
                search.truncated |= hits.truncated;
                let found = hits.items.into_iter().map(|hit| {
                    let d = hit.declaration;
                    SymbolItem {
                        name: d.name,
                        kind: d.kind.label(),
                        container: d.container,
                        path: hit.path,
                        position: Some(Utf16Position {
                            line: d.line,
                            character: d.character,
                        }),
                        external: false,
                        server: hit.source,
                        confidence: hit.confidence,
                    }
                });
                merge_items(search, found);
            }
            Err(message) => search.errors.push(format!("symbol index: {message}")),
        }
        events.push(IdeEvent::Changed);
    }

    /// Look for references to `name` (an identifier) in the index: the
    /// current references providers exported for symbols declared with
    /// that name, then occurrences of the name as a whole word, labelled
    /// textual, where no provider reference covers the line. Runs on a
    /// worker; the answer arrives through [`Ide::poll`]. Replaces the
    /// previous request.
    pub fn request_references_by_name(&mut self, name: &str) -> Result<u64, String> {
        self.mark(crate::invalidations::Invalidation::Search);
        self.clear_references_by_name();
        let name = name.trim();
        if name.is_empty()
            || name.len() > 256
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        {
            return Err("references are looked up by an identifier".into());
        }
        if self.roots.is_empty() {
            return Err("Open a folder first".into());
        }
        self.symbols.reference_generation += 1;
        let generation = self.symbols.reference_generation;
        let cancel = Arc::new(AtomicBool::new(false));
        let words = self.word_search_job(
            name,
            crate::search::SearchLimits {
                max_matches: MAX_REFERENCE_RESULTS,
                ..crate::search::SearchLimits::default()
            },
            Arc::clone(&cancel),
        )?;
        let store = self.index_store().filter(|_| self.symbol_index_enabled());
        let root_ids: Vec<(u64, PathBuf)> = self
            .roots
            .iter()
            .map(|r| (r.id().0, r.root().to_path_buf()))
            .collect();
        let (tx, rx) = bounded(1);
        let waker = Arc::clone(&self.waker);
        let stop = Arc::clone(&cancel);
        let wanted = name.to_owned();
        std::thread::Builder::new()
            .name("reference-lookup".into())
            .spawn(move || {
                let _ = tx.send(find_references(&wanted, store, &root_ids, &words, &stop));
                waker();
            })
            .map_err(|e| e.to_string())?;
        self.symbols.epoch = self.permission_epoch;
        self.symbols.references = Some(ReferenceSearch {
            name: name.to_owned(),
            generation,
            pending: true,
            ..ReferenceSearch::default()
        });
        self.symbols.reference_job = Some(ReferenceJob {
            generation,
            cancel,
            rx,
        });
        Ok(generation)
    }

    /// The current reference lookup and its answer.
    pub fn references_by_name(&self) -> Option<&ReferenceSearch> {
        self.symbols.references.as_ref()
    }

    /// Stop and forget the reference lookup.
    pub fn clear_references_by_name(&mut self) {
        self.mark(crate::invalidations::Invalidation::Search);
        if let Some(job) = self.symbols.reference_job.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.symbols.references = None;
    }

    fn references_tick(&mut self, events: &mut Vec<IdeEvent>) {
        let Some(job) = &self.symbols.reference_job else {
            return;
        };
        let answer = match job.rx.try_recv() {
            Ok(answer) => answer,
            Err(crossbeam_channel::TryRecvError::Empty) => return,
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                Err("the lookup stopped".to_owned())
            }
        };
        let generation = job.generation;
        self.symbols.reference_job = None;
        self.mark(crate::invalidations::Invalidation::Search);
        if self.symbols.epoch != self.permission_epoch {
            self.clear_references_by_name();
            events.push(IdeEvent::Changed);
            return;
        }
        let Some(search) = self
            .symbols
            .references
            .as_mut()
            .filter(|s| s.generation == generation)
        else {
            return;
        };
        search.pending = false;
        match answer {
            Ok((items, truncated, stale)) => {
                search.items = items;
                search.truncated = truncated;
                search.stale = stale;
            }
            Err(message) => search.error = Some(message),
        }
        events.push(IdeEvent::Changed);
    }

    /// From `finish_semantic`: `true` if `tag` was a symbol request.
    pub(crate) fn finish_symbols(
        &mut self,
        tag: u64,
        generation: u64,
        result: Result<SemanticResponse, String>,
        events: &mut Vec<IdeEvent>,
    ) -> bool {
        let Some((key, asked_generation)) = self.symbols.outstanding.remove(&tag) else {
            return false;
        };
        self.mark(crate::invalidations::Invalidation::Search);
        if self.symbols.epoch != self.permission_epoch {
            // The workspace or its permissions changed: nothing is shown.
            self.clear_workspace_symbols();
            events.push(IdeEvent::Changed);
            return true;
        }
        let roots: Vec<PathBuf> = self.roots.iter().map(|r| r.root().to_path_buf()).collect();
        let Some(search) = &mut self.symbols.search else {
            return true;
        };
        search.pending = search.pending.saturating_sub(1);
        if generation != asked_generation {
            search
                .errors
                .push(format!("{}: the language server restarted", key.server_id));
            events.push(IdeEvent::Changed);
            return true;
        }
        match result {
            Ok(SemanticResponse::Symbols { symbols, truncated }) => {
                search.truncated |= truncated;
                let mut found = Vec::new();
                for symbol in symbols {
                    let Some(path) = uri_to_path(&symbol.uri) else {
                        search.skipped += 1;
                        continue;
                    };
                    let kind = kind_label(symbol.kind);
                    if search.scope == SymbolScope::Types && !is_type_kind(kind) {
                        continue;
                    }
                    found.push(SymbolItem {
                        external: !roots.iter().any(|r| path.starts_with(r)),
                        name: symbol.name,
                        kind,
                        container: symbol.container,
                        position: symbol.start.map(|p| Utf16Position {
                            line: p.line,
                            character: p.character,
                        }),
                        path,
                        server: key.server_id.clone(),
                        confidence: Confidence::Derived,
                    });
                }
                merge_items(search, found);
            }
            Ok(_) => search
                .errors
                .push(format!("{}: unexpected answer", key.server_id)),
            Err(message) if message == "cancelled" => {}
            Err(message) => search.errors.push(format!("{}: {message}", key.server_id)),
        }
        events.push(IdeEvent::Changed);
        true
    }
}

/// The reference lookup's work, on its worker.
fn find_references(
    name: &str,
    store: Option<Arc<ide_index_store::IndexStore>>,
    root_ids: &[(u64, PathBuf)],
    words: &crate::search::SearchJob,
    cancel: &AtomicBool,
) -> ReferencesAnswer {
    use crate::indexing::provider_facts::read_current;
    let mut items = Vec::new();
    let mut stale = 0;
    if let Some(store) = &store {
        let declared = read_current(store, &mut |d| d.name == name, &[], cancel)?;
        stale += declared.stale;
        let subjects: Vec<ide_contracts::SymbolId> = declared
            .declarations
            .iter()
            .filter_map(|d| d.fact.subject.clone())
            .collect();
        if !subjects.is_empty() {
            let refs = read_current(store, &mut |_| false, &subjects, cancel)?;
            stale += refs.stale;
            for f in refs.references {
                let ide_contracts::FactTarget::Location(at) = &f.target else {
                    continue;
                };
                let Some((_, root)) = root_ids.iter().find(|(id, _)| *id == at.path.root.0) else {
                    continue;
                };
                items.push(ReferenceItem {
                    path: at
                        .path
                        .path
                        .parts()
                        .fold(root.clone(), |p, part| p.join(part)),
                    line: at.start.line,
                    character: at.start.character,
                    preview: None,
                    confidence: f.provenance.confidence,
                    source: f.provenance.source.provider().to_owned(),
                });
            }
        }
    }
    let mut truncated = false;
    match words.run() {
        crate::search::SearchOutput::Text(results) => {
            truncated = results.truncated.is_some();
            for hit in results.hits {
                let line = u32::try_from(hit.line).unwrap_or(u32::MAX);
                // A provider reference on the line answers for it.
                if items.iter().any(|i| {
                    i.path == hit.path && i.line == line && i.confidence != Confidence::Textual
                }) {
                    continue;
                }
                items.push(ReferenceItem {
                    path: hit.path,
                    line,
                    character: u32::try_from(hit.columns.start).unwrap_or(u32::MAX),
                    preview: Some(hit.preview),
                    confidence: Confidence::Textual,
                    source: "text".into(),
                });
            }
        }
        crate::search::SearchOutput::Files(..) => {}
    }
    items.sort_by(|a, b| {
        (a.confidence, &a.path, a.line, a.character).cmp(&(
            b.confidence,
            &b.path,
            b.line,
            b.character,
        ))
    });
    if items.len() > MAX_REFERENCE_RESULTS {
        items.truncate(MAX_REFERENCE_RESULTS);
        truncated = true;
    }
    Ok((items, truncated, stale))
}

/// Add `found` to the search: an approximate result and a surer one for
/// the same name in the same file within [`SAME_PLACE_LINES`] lines are
/// one symbol, and the surer one stays. Workspace files first, then by
/// name and place; at most [`MAX_SYMBOL_RESULTS`].
/// The bare name of a symbol as some servers decorate it: csharp-ls
/// reports `decimal Pricing.WithVat(decimal net)` for `WithVat`. The part
/// before any parameter list, after the last space, `.` or `::`.
fn base_name(name: &str) -> &str {
    let head = name.split(['(', '<']).next().unwrap_or(name).trim_end();
    head.rsplit([' ', '.', ':']).next().unwrap_or(head)
}

pub(crate) fn merge_items(search: &mut SymbolSearch, found: impl IntoIterator<Item = SymbolItem>) {
    let line = |i: &SymbolItem| i.position.map_or(0, |p| p.line);
    let same = |a: &SymbolItem, b: &SymbolItem| {
        a.path == b.path
            && line(a).abs_diff(line(b)) <= SAME_PLACE_LINES
            && base_name(&a.name) == base_name(&b.name)
    };
    for item in found {
        if let Some(i) = search
            .items
            .iter()
            .position(|old| same(old, &item) && old.confidence != item.confidence)
        {
            // `Confidence` orders surest first.
            if item.confidence < search.items[i].confidence {
                search.items[i] = item;
            }
            continue;
        }
        if search.items.len() >= MAX_SYMBOL_RESULTS {
            search.truncated = true;
            break;
        }
        search.items.push(item);
    }
    search.items.sort_by(|a, b| {
        (a.external, &a.name, &a.path, line(a)).cmp(&(b.external, &b.name, &b.path, line(b)))
    });
}

#[cfg(test)]
mod merge_tests {
    use super::*;

    fn item(name: &str, path: &str, line: u32, confidence: Confidence) -> SymbolItem {
        SymbolItem {
            name: name.into(),
            kind: "struct",
            container: None,
            path: PathBuf::from(path),
            position: Some(Utf16Position { line, character: 0 }),
            external: false,
            server: if confidence == Confidence::Approximate {
                SYNTAX_SOURCE.into()
            } else {
                "rust-analyzer".into()
            },
            confidence,
        }
    }

    #[test]
    fn decorated_server_names_match_the_bare_syntax_name() {
        assert_eq!(base_name("decimal Pricing.WithVat(decimal net)"), "WithVat");
        assert_eq!(base_name("Shop::Order::total"), "total");
        assert_eq!(base_name("List<T>"), "List");
        assert_eq!(base_name("WithVat"), "WithVat");
        let mut search = SymbolSearch::default();
        merge_items(
            &mut search,
            [item("WithVat", "a.cs", 5, Confidence::Approximate)],
        );
        merge_items(
            &mut search,
            [
                item(
                    "decimal Pricing.WithVat(decimal net)",
                    "a.cs",
                    5,
                    Confidence::Derived,
                ),
                item("Pricing", "a.cs", 3, Confidence::Derived),
            ],
        );
        assert_eq!(search.items.len(), 2, "{:?}", search.items);
        assert!(
            search
                .items
                .iter()
                .all(|i| i.confidence == Confidence::Derived)
        );
    }

    #[test]
    fn surer_results_replace_approximate_ones_in_either_order() {
        for server_first in [false, true] {
            let mut search = SymbolSearch::default();
            let syntax = vec![
                item("Order", "/w/a.rs", 10, Confidence::Approximate),
                item("Order", "/w/b.rs", 4, Confidence::Approximate),
                item("Line", "/w/a.rs", 30, Confidence::Approximate),
            ];
            // The server reports Order two lines higher (an attribute) and
            // another Order far away in the same file.
            let live = vec![
                item("Order", "/w/a.rs", 8, Confidence::Derived),
                item("Order", "/w/a.rs", 60, Confidence::Derived),
            ];
            if server_first {
                merge_items(&mut search, live);
                merge_items(&mut search, syntax);
            } else {
                merge_items(&mut search, syntax);
                merge_items(&mut search, live);
            }
            let got: Vec<(&str, &str, u32, Confidence)> = search
                .items
                .iter()
                .map(|i| {
                    (
                        i.name.as_str(),
                        i.path.to_str().unwrap(),
                        i.position.unwrap().line,
                        i.confidence,
                    )
                })
                .collect();
            assert_eq!(
                got,
                [
                    ("Line", "/w/a.rs", 30, Confidence::Approximate),
                    ("Order", "/w/a.rs", 8, Confidence::Derived),
                    ("Order", "/w/a.rs", 60, Confidence::Derived),
                    ("Order", "/w/b.rs", 4, Confidence::Approximate),
                ],
                "server first: {server_first}"
            );
            assert_eq!(search.approximate(), 2);
        }
    }

    #[test]
    fn the_limit_holds_across_sources() {
        let mut search = SymbolSearch::default();
        let many = (0..MAX_SYMBOL_RESULTS as u32 + 10)
            .map(|i| item(&format!("s{i}"), "/w/a.rs", i * 10, Confidence::Approximate));
        merge_items(&mut search, many);
        assert_eq!(search.items.len(), MAX_SYMBOL_RESULTS);
        assert!(search.truncated);
    }
}
