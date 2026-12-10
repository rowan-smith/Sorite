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

use std::collections::HashMap;
use std::path::PathBuf;

use ide_languages::lsp::semantic::{SemanticOp, SemanticRequest, SemanticResponse};
use ide_languages::lsp::{ServiceKey, ServiceState, path_to_uri, uri_to_path};
use ide_text::Utf16Position;

use super::{Ide, IdeEvent};

/// Most results kept for one query, over all servers.
pub const MAX_SYMBOL_RESULTS: usize = 5_000;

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
    /// The server that found it.
    pub server: String,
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
}

#[derive(Debug, Default)]
pub(crate) struct SymbolState {
    search: Option<SymbolSearch>,
    /// tag -> (service, service generation)
    outstanding: HashMap<u64, (ServiceKey, u64)>,
    epoch: u64,
    generation: u64,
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
            ..SymbolSearch::default()
        };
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
        if search.servers == 0 && search.errors.is_empty() {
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
                for symbol in symbols {
                    if search.items.len() >= MAX_SYMBOL_RESULTS {
                        search.truncated = true;
                        break;
                    }
                    let Some(path) = uri_to_path(&symbol.uri) else {
                        search.skipped += 1;
                        continue;
                    };
                    search.items.push(SymbolItem {
                        external: !roots.iter().any(|r| path.starts_with(r)),
                        name: symbol.name,
                        kind: kind_label(symbol.kind),
                        container: symbol.container,
                        position: symbol.start.map(|p| Utf16Position {
                            line: p.line,
                            character: p.character,
                        }),
                        path,
                        server: key.server_id.clone(),
                    });
                }
                // Workspace files first, then by name and place.
                search.items.sort_by(|a, b| {
                    (a.external, &a.name, &a.path).cmp(&(b.external, &b.name, &b.path))
                });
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
