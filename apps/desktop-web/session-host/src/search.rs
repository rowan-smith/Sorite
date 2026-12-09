//! Quick open and find in files, through the core's background walks
//! (`ide_core::search`): the same exclusions, limits and matching as the
//! egui app. Both answer at once with what the core has and start work if
//! needed; `searchChanged` says when there is more.

use std::hash::{Hash, Hasher};

use ide_core::search::{SearchLimits, SearchState};
use serde::Serialize;

use crate::editing::WireQuery;
use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

/// Quick-open results returned at most.
pub const MAX_QUICK_OPEN: usize = 200;
/// Find-in-files hits sent to the page (the core stops at its own limit).
pub const MAX_WIRE_HITS: usize = 2000;
/// Characters of a hit's line sent for display.
const PREVIEW_CHARS: usize = 200;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuickOpenReply {
    /// The file list has arrived; until then `paths` is empty and
    /// `searchChanged` follows.
    pub ready: bool,
    /// Workspace-relative, best match first.
    pub paths: Vec<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireHit {
    pub path: String,
    /// Zero-based line.
    pub line: usize,
    /// Match start in the line, in characters (Unicode scalar values).
    pub column: usize,
    pub preview: String,
    /// The match in `preview`, UTF-16 `[from, to)`.
    pub from: usize,
    pub to: usize,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireSearch {
    Idle,
    /// Hits found so far stream in (`searchChanged` as they arrive).
    Running {
        hits: Vec<WireHit>,
        total: usize,
        files_searched: usize,
    },
    Done {
        hits: Vec<WireHit>,
        /// Hits the core found (may be more than `hits`).
        total: usize,
        files_searched: usize,
        /// Why the search stopped early.
        truncated: Option<String>,
    },
    Failed {
        message: String,
    },
}

fn utf16(s: &str) -> usize {
    s.encode_utf16().count()
}

/// A window of the line around the match, and the match in it (UTF-16).
fn preview(line: &str, start: usize, end: usize) -> (String, usize, usize) {
    let chars: Vec<char> = line.chars().collect();
    let start = start.min(chars.len());
    let end = end.clamp(start, chars.len());
    let first = start.saturating_sub(40);
    let last = (first + PREVIEW_CHARS).max(end).min(chars.len());
    let before: String = chars[first..start].iter().collect();
    let hit: String = chars[start..end].iter().collect();
    let after: String = chars[end..last].iter().collect();
    let prefix = if first > 0 { "…" } else { "" };
    let from = utf16(prefix) + utf16(&before);
    (
        format!("{prefix}{before}{hit}{after}"),
        from,
        from + utf16(&hit),
    )
}

/// Symbol results sent to the page per query.
pub const MAX_WIRE_SYMBOLS: usize = 500;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireSymbol {
    pub name: String,
    pub kind: String,
    pub container: Option<String>,
    /// Workspace path, or the file name outside the workspace.
    pub path: String,
    /// The file is outside every root (a dependency).
    pub external: bool,
    /// Zero-based line, when the server said where.
    pub line: Option<u32>,
    pub server: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireSymbols {
    pub query: String,
    /// Pass back to `open_symbol`.
    pub query_generation: u32,
    pub symbols: Vec<WireSymbol>,
    /// Servers still answering (results stream in with `searchChanged`).
    pub pending: usize,
    pub servers: usize,
    pub truncated: bool,
    pub errors: Vec<String>,
}

impl Owner {
    /// Ask the running language servers for symbols (cancels the previous
    /// query); answers stream in with `searchChanged`.
    pub fn symbol_search(&mut self, query: &str) -> Result<u32, BridgeError> {
        if query.len() > 1024 {
            return Err(BridgeError::invalid("query length"));
        }
        if self.ide.workspace().is_none() {
            return Err(BridgeError::NoWorkspace);
        }
        self.ide
            .request_workspace_symbols(query)
            .map(|g| g as u32)
            .map_err(BridgeError::Invalid)
    }

    pub fn cancel_symbol_search(&mut self) {
        self.ide.clear_workspace_symbols();
    }

    pub fn symbol_results(&self) -> Option<WireSymbols> {
        let search = self.ide.workspace_symbols()?;
        Some(WireSymbols {
            query: search.query.clone(),
            query_generation: search.generation as u32,
            symbols: search
                .items
                .iter()
                .take(MAX_WIRE_SYMBOLS)
                .map(|s| WireSymbol {
                    name: s.name.chars().take(PREVIEW_CHARS).collect(),
                    kind: s.kind.to_owned(),
                    container: s
                        .container
                        .as_ref()
                        .map(|c| c.chars().take(PREVIEW_CHARS).collect()),
                    path: self.wire_path(&s.path),
                    external: s.external,
                    line: s.position.map(|p| p.line),
                    server: s.server.clone(),
                })
                .collect(),
            pending: search.pending,
            servers: search.servers,
            truncated: search.truncated || search.items.len() > MAX_WIRE_SYMBOLS,
            errors: search.errors.iter().take(20).cloned().collect(),
        })
    }

    /// Go to result `index` of the query numbered `query_generation`.
    pub fn open_symbol(&mut self, query_generation: u32, index: usize) -> Result<(), BridgeError> {
        if index >= MAX_WIRE_SYMBOLS {
            return Err(BridgeError::invalid("no such symbol"));
        }
        let current = self
            .ide
            .workspace_symbols()
            .map(|s| s.generation)
            .filter(|g| *g as u32 == query_generation)
            .ok_or_else(|| BridgeError::invalid("the symbol list changed"))?;
        let events = self
            .ide
            .open_workspace_symbol(current, index)
            .map_err(BridgeError::Invalid)?;
        self.handle_ide_events(events);
        Ok(())
    }

    /// Files matching `query`, best first; starts listing the folder the
    /// first time.
    pub fn quick_open(&mut self, query: &str, limit: usize) -> Result<QuickOpenReply, BridgeError> {
        if self.ide.workspace().is_none() {
            return Err(BridgeError::NoWorkspace);
        }
        if query.len() > 1024 {
            return Err(BridgeError::invalid("query length"));
        }
        if !self.ide.file_list_ready() {
            self.ide
                .request_file_list()
                .map_err(|_| BridgeError::Busy)?;
            return Ok(QuickOpenReply {
                ready: false,
                paths: Vec::new(),
            });
        }
        if self.ide.file_list_stale() {
            // Files changed: answer from the current list while a new one
            // is made (`searchChanged` when it arrives).
            let _ = self.ide.request_file_list();
        }
        let paths = self
            .ide
            .quick_open(query, limit.clamp(1, MAX_QUICK_OPEN))
            .iter()
            .map(|p| self.wire_path(p))
            .collect();
        Ok(QuickOpenReply { ready: true, paths })
    }

    /// Search the folder (cancels a running search).
    pub fn search_workspace(&mut self, query: &WireQuery) -> Result<(), BridgeError> {
        if self.ide.workspace().is_none() {
            return Err(BridgeError::NoWorkspace);
        }
        let query = query.to_core()?;
        self.ide
            .search_workspace(&query, SearchLimits::default())
            .map_err(BridgeError::Invalid)
    }

    pub fn cancel_search(&mut self) {
        self.ide.cancel_search();
    }

    pub fn search_results(&self) -> WireSearch {
        match self.ide.search_state() {
            SearchState::Idle => WireSearch::Idle,
            SearchState::Running => {
                let (hits, files_searched) = self.ide.search_partial().unwrap_or_default();
                WireSearch::Running {
                    total: hits.len(),
                    hits: self.wire_hits(&hits),
                    files_searched,
                }
            }
            SearchState::Failed(message) => WireSearch::Failed {
                message: message.clone(),
            },
            SearchState::Done(results) => WireSearch::Done {
                hits: self.wire_hits(&results.hits),
                total: results.hits.len(),
                files_searched: results.files_searched,
                truncated: results.truncated.clone(),
            },
        }
    }

    fn wire_hits(&self, hits: &[ide_core::search::SearchHit]) -> Vec<WireHit> {
        hits.iter()
            .take(MAX_WIRE_HITS)
            .map(|h| {
                let (preview, from, to) = preview(&h.preview, h.columns.start, h.columns.end);
                WireHit {
                    path: self.wire_path(&h.path),
                    line: h.line,
                    column: h.columns.start,
                    preview,
                    from,
                    to,
                }
            })
            .collect()
    }

    /// After a poll: `searchChanged` when results or the file list moved.
    pub(crate) fn report_search_changes(&mut self) {
        let fingerprint = self.search_fingerprint();
        if fingerprint != self.search_seen {
            self.search_seen = fingerprint;
            self.emit(Event::SearchChanged);
        }
    }

    pub(crate) fn search_fingerprint(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.ide.file_list_ready().hash(&mut h);
        self.ide.file_list_stale().hash(&mut h);
        match self.ide.search_state() {
            SearchState::Idle => 0u8.hash(&mut h),
            SearchState::Running => {
                1u8.hash(&mut h);
                // Partial hits stream in; sent pages stop at the wire limit.
                let (hits, _) = self.ide.search_partial_count().unwrap_or_default();
                hits.min(MAX_WIRE_HITS + 1).hash(&mut h);
            }
            SearchState::Done(r) => {
                2u8.hash(&mut h);
                (r.hits.len(), r.files_searched, &r.truncated).hash(&mut h);
                r.hits.first().map(|h| (&h.path, h.line)).hash(&mut h);
            }
            SearchState::Failed(m) => (3u8, m).hash(&mut h),
        }
        if let Some(symbols) = self.ide.workspace_symbols() {
            (
                symbols.generation,
                symbols.items.len(),
                symbols.pending,
                symbols.errors.len(),
            )
                .hash(&mut h);
        }
        h.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::preview;

    #[test]
    fn previews_keep_the_match_and_count_utf16() {
        let (text, from, to) = preview("a😀 needle b", 3, 9);
        assert_eq!(text, "a😀 needle b");
        assert_eq!(
            &text.encode_utf16().collect::<Vec<_>>()[from..to],
            "needle".encode_utf16().collect::<Vec<_>>()
        );
        let long = format!("{}needle", "x".repeat(300));
        let (text, from, to) = preview(&long, 300, 306);
        assert!(text.starts_with('…'));
        let units: Vec<u16> = text.encode_utf16().collect();
        assert_eq!(String::from_utf16(&units[from..to]).unwrap(), "needle");
    }
}
