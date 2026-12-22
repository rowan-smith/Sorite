//! The Search window's Structural mode (P4-019): a pattern of code with
//! `$name` placeholders, matched by syntax on the workspace or by the
//! language server of the active file when it offers structural search,
//! a reviewed replace, and saved queries. Frontend-neutral.

use ide_core::Ide;
use ide_core::documents::DocumentId;
use ide_core::structural_search::{
    MatchOrigin, SavedQuery, SavedQueryKind, StructuralHit, StructuralQuery, StructuralState,
    structural_languages,
};
use ide_core::transaction::EditProposal;

use super::search::{ActiveEditor, Open, ScopeChoice};

/// The Structural mode's fields and saved queries.
#[derive(Debug)]
pub struct Structural {
    /// The mode is shown instead of text search.
    pub on: bool,
    /// The grammar's name (`rust`, `typescript`, ...).
    pub language: String,
    pub pattern: String,
    pub replacement: String,
    /// The replacement is used (else the search only finds).
    pub show_replace: bool,
    /// Ask the active file's language server, matching by meaning.
    pub use_server: bool,
    /// The name typed for saving a query.
    pub query_name: String,
    /// Saved queries, read when first needed and again after a change.
    pub saved: Option<Vec<SavedQuery>>,
    /// The active file's server offers structural search (the host sets
    /// it from [`Structural::server_available`] before drawing).
    pub server_offered: bool,
    /// The results show a saved symbol query's answer, not a pattern's.
    pub showing_symbols: bool,
    /// A symbol name to save as a query, with the kinds to keep.
    pub symbol_query: String,
    /// Kind labels, comma-separated (`interface, class`).
    pub symbol_kinds: String,
}

impl Default for Structural {
    fn default() -> Self {
        Self {
            on: false,
            language: "rust".into(),
            pattern: String::new(),
            replacement: String::new(),
            show_replace: false,
            use_server: false,
            query_name: String::new(),
            saved: None,
            server_offered: false,
            showing_symbols: false,
            symbol_query: String::new(),
            symbol_kinds: String::new(),
        }
    }
}

/// What to save under the typed name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveKind {
    /// The pattern (and replacement) in the fields.
    Pattern,
    /// Implementations of the symbol at the caret.
    Implementations,
    /// Callers of the symbol at the caret.
    Callers,
    /// Symbols named like the typed name, of the typed kinds.
    Symbols,
}

/// One result row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuralRow {
    /// `file:line`.
    pub place: String,
    /// The matched text (or the line, for a server's match).
    pub text: String,
    /// What the match becomes, if replacing.
    pub replacement: Option<String>,
    pub open: Open,
}

impl Structural {
    /// The languages the mode offers.
    pub fn languages() -> Vec<&'static str> {
        structural_languages()
    }

    pub fn query(&self) -> StructuralQuery {
        StructuralQuery {
            language: self.language.clone(),
            pattern: self.pattern.clone(),
            replacement: (self.show_replace && !self.replacement.is_empty())
                .then(|| self.replacement.clone()),
        }
    }

    /// Whether the active file's server matches by meaning.
    pub fn server_available(ide: &Ide, doc: Option<DocumentId>) -> bool {
        doc.is_some_and(|d| ide.semantic_structural_available(d))
    }

    /// Search: by the server of `doc` when asked and offered, else by
    /// syntax in the scope.
    pub fn run(
        &mut self,
        ide: &mut Ide,
        scope: ScopeChoice,
        active: &ActiveEditor,
        doc: Option<DocumentId>,
    ) -> Result<(), String> {
        if self.pattern.trim().is_empty() {
            return Err("Type a pattern first".into());
        }
        self.showing_symbols = false;
        let query = self.query();
        if self.use_server {
            let doc = doc
                .filter(|d| ide.semantic_structural_available(*d))
                .ok_or("The active file's language server does not offer structural search")?;
            return ide.semantic_structural(doc, &query);
        }
        let target = scope.target(ide, active)?;
        ide.start_structural_search(&query, &target)
    }

    pub fn cancel(&self, ide: &mut Ide) {
        ide.cancel_structural_search();
    }

    /// The reviewable replace of a finished syntactic search. A server's
    /// replace is proposed by the server when the search runs.
    pub fn replace(&self, ide: &Ide) -> Result<EditProposal, String> {
        ide.structural_replace_proposal()
    }

    /// The status line.
    pub fn status(&self, ide: &Ide) -> String {
        if self.showing_symbols {
            let Some(s) = ide.workspace_symbols() else {
                return String::new();
            };
            let n = s.items.len();
            let mut text = format!(
                "{n} {} named like `{}` of kinds {}",
                if n == 1 { "symbol" } else { "symbols" },
                s.query,
                s.kinds.join(", ")
            );
            if s.pending > 0 || s.index_pending {
                text.push_str(" (still searching)");
            }
            return text;
        }
        let Some(r) = ide.structural_results() else {
            return String::new();
        };
        let by = r.origin.label();
        match &r.state {
            StructuralState::Running => format!("Searching ({by})…"),
            StructuralState::Failed(e) => e.clone(),
            StructuralState::Done => {
                let n = r.hits.len();
                let mut s = format!("{n} {} ({by})", if n == 1 { "match" } else { "matches" });
                if r.origin == MatchOrigin::Syntactic {
                    s.push_str(&format!(", {} files parsed", r.files_searched));
                    if r.files_skipped > 0 {
                        s.push_str(&format!(", {} skipped", r.files_skipped));
                    }
                }
                if let Some(why) = &r.truncated {
                    s.push_str(&format!(" ({why})"));
                }
                s
            }
        }
    }

    /// The result rows.
    pub fn rows(
        &self,
        ide: &Ide,
        mut shown: impl FnMut(&std::path::Path) -> String,
    ) -> Vec<StructuralRow> {
        if self.showing_symbols {
            let Some(s) = ide.workspace_symbols() else {
                return Vec::new();
            };
            return s
                .items
                .iter()
                .map(|item| {
                    let line = item.position.map_or(0, |p| p.line as usize);
                    StructuralRow {
                        place: format!("{}:{}", shown(&item.path), line + 1),
                        text: format!(
                            "{} {}{}",
                            item.kind,
                            item.name,
                            if item.is_approximate() {
                                " (from syntax)"
                            } else {
                                ""
                            }
                        ),
                        replacement: None,
                        open: Open {
                            path: item.path.clone(),
                            line,
                            column: item.position.map_or(0, |p| p.character as usize),
                        },
                    }
                })
                .collect();
        }
        let Some(r) = ide.structural_results() else {
            return Vec::new();
        };
        r.hits.iter().map(|h| row(h, &mut shown)).collect()
    }

    /// Whether the finished results can be replaced here.
    pub fn can_replace(ide: &Ide) -> bool {
        ide.structural_results().is_some_and(|r| {
            r.state == StructuralState::Done
                && r.origin == MatchOrigin::Syntactic
                && r.hits.iter().any(|h| h.replacement.is_some())
        })
    }

    pub fn saved<'a>(&'a mut self, ide: &mut Ide) -> &'a [SavedQuery] {
        self.saved.get_or_insert_with(|| ide.saved_queries())
    }

    /// Save under the typed name.
    pub fn save(
        &mut self,
        ide: &mut Ide,
        kind: SaveKind,
        doc: Option<DocumentId>,
    ) -> Result<String, String> {
        let name = self.query_name.trim().to_owned();
        if name.is_empty() {
            return Err("Type a name for the query first".into());
        }
        let caret = || {
            doc.and_then(|d| ide.symbol_at_caret(d))
                .ok_or_else(|| "Put the caret on a symbol first".to_owned())
        };
        let kind = match kind {
            SaveKind::Pattern => {
                if self.pattern.trim().is_empty() {
                    return Err("Type a pattern first".into());
                }
                SavedQueryKind::Structural {
                    query: self.query(),
                }
            }
            SaveKind::Implementations => {
                let (symbol, path, line, column) = caret()?;
                SavedQueryKind::Implementations {
                    symbol,
                    path,
                    line,
                    column,
                }
            }
            SaveKind::Callers => {
                let (symbol, path, line, column) = caret()?;
                SavedQueryKind::Callers {
                    symbol,
                    path,
                    line,
                    column,
                }
            }
            SaveKind::Symbols => {
                let query = self.symbol_query.trim().to_owned();
                if query.is_empty() {
                    return Err("Type a symbol name first".into());
                }
                let kinds: Vec<String> = self
                    .symbol_kinds
                    .split(',')
                    .map(|k| k.trim().to_ascii_lowercase())
                    .filter(|k| !k.is_empty())
                    .collect();
                if kinds.is_empty() {
                    return Err("Type the kinds to keep, such as interface, class".into());
                }
                SavedQueryKind::Symbols { query, kinds }
            }
        };
        ide.save_query(SavedQuery {
            name: name.clone(),
            kind,
        })?;
        self.query_name.clear();
        self.saved = None;
        Ok(name)
    }

    /// Run a saved query; a structural one also fills the fields.
    pub fn use_saved(&mut self, ide: &mut Ide, query: &SavedQuery) -> Result<(), String> {
        self.showing_symbols = matches!(query.kind, SavedQueryKind::Symbols { .. });
        if let SavedQueryKind::Structural { query: q } = &query.kind {
            self.language = q.language.clone();
            self.pattern = q.pattern.clone();
            self.show_replace = q.replacement.is_some();
            self.replacement = q.replacement.clone().unwrap_or_default();
            self.use_server = false;
        }
        ide.run_saved_query(query)
    }

    pub fn delete_saved(&mut self, ide: &mut Ide, name: &str) {
        ide.delete_saved_query(name);
        self.saved = None;
    }
}

/// What a saved query does, for its menu entry.
pub fn describe(query: &SavedQuery) -> String {
    match &query.kind {
        SavedQueryKind::Structural { query: q } => format!("{}: {}", q.language, q.pattern),
        SavedQueryKind::Symbols { query, kinds } => {
            format!("symbols `{query}` of kinds {}", kinds.join(", "))
        }
        SavedQueryKind::Implementations { symbol, .. } => format!("implementations of {symbol}"),
        SavedQueryKind::Callers { symbol, .. } => format!("callers of {symbol}"),
    }
}

fn row(h: &StructuralHit, shown: &mut impl FnMut(&std::path::Path) -> String) -> StructuralRow {
    StructuralRow {
        place: format!("{}:{}", shown(&h.path), h.line + 1),
        text: if h.text.is_empty() {
            h.preview.trim().to_owned()
        } else {
            h.text.lines().next().unwrap_or_default().to_owned()
        },
        replacement: h.replacement.clone(),
        open: Open {
            path: h.path.clone(),
            line: h.line,
            column: h.column,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_query_uses_the_replacement_only_when_shown() {
        let mut s = Structural {
            pattern: "$a.unwrap()".into(),
            replacement: "$a?".into(),
            ..Structural::default()
        };
        assert_eq!(s.query().replacement, None);
        s.show_replace = true;
        assert_eq!(s.query().replacement.as_deref(), Some("$a?"));
        assert!(Structural::languages().contains(&"rust"));
    }

    #[test]
    fn saved_queries_describe_themselves() {
        let q = SavedQuery {
            name: "n".into(),
            kind: SavedQueryKind::Callers {
                symbol: "add".into(),
                path: "a.rs".into(),
                line: 0,
                column: 0,
            },
        };
        assert_eq!(describe(&q), "callers of add");
    }
}
