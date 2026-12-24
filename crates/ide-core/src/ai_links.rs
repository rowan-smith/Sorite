//! Links in AI answers (Phase 3 036): which names in an answer the
//! conversation may turn into links, decided by the core for every
//! frontend.
//!
//! - **Files**: `path` or `path:line` naming a file that exists inside an
//!   open root (after the root's label when several are open) and that the
//!   outbound path policy would share. URLs, absolute paths and anything
//!   outside stay plain text.
//! - **Symbols**: a name in backticks (`parse_config`, `Config::load`)
//!   matching a symbol of the current outline (the active document's, at
//!   its current revision). The last segment is matched, exactly. Nothing
//!   is asked of a language server, and nothing is guessed.
//!
//! - **Workspace symbols** (P4-011): [`Ide::request_answer_symbol_links`]
//!   resolves the backticked names through the symbol index (P4-006) on a
//!   worker, across every open root. A name matching one declaration is a
//!   link; one matching several is a choice ([`AnswerLink::Choice`]), never
//!   a guessed target. A qualified name (`Config::load`) keeps only
//!   declarations whose container is the qualifier. Files in roots whose
//!   AI sharing is off, or that the outbound path policy refuses, are
//!   never offered. The answer carries the index's state when it was
//!   asked, and is refused as stale once that changed.
//!
//! A link is a place to open, never an action. Bounded by [`MAX_LINKS`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crossbeam_channel::{Receiver, bounded};

use crate::Ide;
use crate::indexing::declarations::DeclarationHits;

/// Places offered for one ambiguous name, at most.
pub const MAX_CHOICES: usize = 20;

/// Most links one answer gets.
pub const MAX_LINKS: usize = 32;
/// Longest token considered.
const MAX_TOKEN_CHARS: usize = 400;

/// One link in an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerLink {
    /// A file inside an open root; `line` is 1-based.
    File {
        /// As written in the answer.
        text: String,
        path: PathBuf,
        line: Option<u32>,
    },
    /// A symbol of the current outline, or the one declaration in the
    /// workspace with that name.
    Symbol {
        /// As written in the answer, without the backticks.
        text: String,
        path: PathBuf,
        /// 1-based line of the symbol's name.
        line: u32,
    },
    /// A name declared in several places: the person chooses.
    Choice {
        text: String,
        places: Vec<SymbolPlace>,
        /// More places matched than are offered.
        truncated: bool,
    },
}

/// One declaration offered for a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolPlace {
    pub path: PathBuf,
    /// 1-based line of the name.
    pub line: u32,
    /// The enclosing declaration, when the index knows it.
    pub container: Option<String>,
    /// `function`, `struct`, … from syntax.
    pub kind: &'static str,
}

/// What a workspace symbol lookup depends on: when any of it changes, its
/// answer is stale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinkStamp {
    roots: u64,
    epoch: u64,
    /// Files indexed and forgotten by the symbol index so far.
    index: (u64, u64),
    /// Revisions of the open documents (unsaved text is read from them).
    documents: Vec<(crate::documents::DocumentId, ide_text::Revision)>,
}

/// A workspace symbol lookup for one answer, held by the caller (the
/// conversation that shows the answer); dropping it cancels the worker.
#[derive(Debug)]
pub struct SymbolLinkLookup {
    stamp: LinkStamp,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<Vec<(String, DeclarationHits)>, String>>,
}

impl Drop for SymbolLinkLookup {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Where a workspace symbol lookup is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SymbolLinks {
    /// Still looking.
    Pending,
    /// The links, in the answer's order.
    Ready(Vec<AnswerLink>),
    /// The index, the folders, the permissions or a document changed
    /// since it was asked: ask again.
    Stale,
    Failed(String),
}

impl Ide {
    /// The links in an AI answer `text` (see the module documentation).
    pub fn ai_answer_links(&self, text: &str) -> Vec<AnswerLink> {
        let mut links = Vec::new();
        for raw in text.split(|c: char| c.is_whitespace() || "`'\"()[]<>,".contains(c)) {
            if links.len() >= MAX_LINKS {
                return links;
            }
            let token = raw.trim_end_matches(['.', ':', ';']);
            if token.is_empty() || token.len() > MAX_TOKEN_CHARS || token.contains("://") {
                continue;
            }
            if let Some(link) = self.file_link(token)
                && !links.contains(&link)
            {
                links.push(link);
            }
        }
        for name in backticked(text) {
            if links.len() >= MAX_LINKS {
                break;
            }
            if let Some(link) = self.symbol_link(name)
                && !links.contains(&link)
            {
                links.push(link);
            }
        }
        links
    }

    fn file_link(&self, token: &str) -> Option<AnswerLink> {
        let (path, line) = match token.rsplit_once(':') {
            Some((p, l)) if !l.is_empty() && l.chars().all(|c| c.is_ascii_digit()) => {
                (p, Some(l.parse::<u32>().ok().filter(|l| *l > 0)?))
            }
            _ => (token, None),
        };
        // Only relative names with an extension: plain words stay words.
        if Path::new(path).extension().is_none() || ide_ai::edit::check_relative(path).is_err() {
            return None;
        }
        let roots = self.roots();
        let (root, inner) = match path.split_once('/') {
            Some((label, rest)) if roots.len() > 1 => match self.root_by_label(label) {
                Some(r) => (r.root().to_path_buf(), rest),
                None => (roots.first()?.root().to_path_buf(), path),
            },
            _ => (roots.first()?.root().to_path_buf(), path),
        };
        let files = crate::workspace_fs::WorkspaceFs::open(&root).ok()?;
        let rel = files.relative(Path::new(inner)).ok()?;
        if !matches!(files.check_file(&rel), Ok(true)) {
            return None;
        }
        let full = files.join(&rel);
        self.share_path(&full).ok()?;
        Some(AnswerLink::File {
            text: token.to_owned(),
            path: full,
            line,
        })
    }

    fn symbol_link(&self, name: &str) -> Option<AnswerLink> {
        let last = symbol_name(name)?;
        let doc = self.outline_document()?;
        let outline = self.outline(doc)?;
        let document = self.document(doc)?;
        self.share_path(&document.path).ok()?;
        let entry = outline.entries.iter().find(|e| e.name == last)?;
        let line = document
            .text
            .char_to_line(entry.selection.start.min(document.text.len_chars()));
        Some(AnswerLink::Symbol {
            text: name.to_owned(),
            path: document.path.clone(),
            line: u32::try_from(line + 1).unwrap_or(u32::MAX),
        })
    }
}

impl Ide {
    pub(crate) fn link_stamp(&self) -> LinkStamp {
        LinkStamp {
            roots: self.roots_generation(),
            epoch: self.permission_epoch(),
            index: self
                .indexing_status()
                .map_or((0, 0), |s| (s.indexed, s.forgotten)),
            documents: self.documents().map(|d| (d.id, d.revision())).collect(),
        }
    }

    /// Resolve the backticked names of an AI answer through the symbol
    /// index, on a worker (see the module documentation). `None` when the
    /// answer names nothing or the symbol index is off; then only
    /// [`Ide::ai_answer_links`] applies.
    pub fn request_answer_symbol_links(&self, text: &str) -> Option<SymbolLinkLookup> {
        let mut names: Vec<String> = Vec::new();
        for name in backticked(text) {
            if names.len() >= MAX_LINKS {
                break;
            }
            if symbol_name(name).is_some() && !names.iter().any(|n| n == name) {
                names.push(name.to_owned());
            }
        }
        if names.is_empty() {
            return None;
        }
        let lookups: Vec<(String, crate::indexing::declarations::DeclarationLookup)> = names
            .into_iter()
            .filter_map(|name| {
                let last = symbol_name(&name)?.to_owned();
                Some((name, self.declaration_lookup(&last, false)?))
            })
            .collect();
        if lookups.is_empty() {
            return None;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = bounded(1);
        let waker = self.waker_handle();
        let stop = Arc::clone(&cancel);
        std::thread::Builder::new()
            .name("answer-symbol-links".into())
            .spawn(move || {
                let mut out = Vec::with_capacity(lookups.len());
                for (name, lookup) in lookups {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    match lookup.run(&stop) {
                        Ok(hits) => out.push((name, hits)),
                        Err(e) => {
                            let _ = tx.send(Err(e));
                            waker();
                            return;
                        }
                    }
                }
                let _ = tx.send(Ok(out));
                waker();
            })
            .ok()?;
        Some(SymbolLinkLookup {
            stamp: self.link_stamp(),
            cancel,
            rx,
        })
    }

    /// The links a [`SymbolLinkLookup`] found, once it has: exact names
    /// only, in roots that may be shared, a choice where a name is
    /// declared more than once.
    pub fn answer_symbol_links(&self, lookup: &SymbolLinkLookup) -> SymbolLinks {
        if self.link_stamp() != lookup.stamp {
            return SymbolLinks::Stale;
        }
        let found = match lookup.rx.try_recv() {
            Ok(Ok(found)) => found,
            Ok(Err(e)) => return SymbolLinks::Failed(e),
            Err(crossbeam_channel::TryRecvError::Empty) => return SymbolLinks::Pending,
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                return SymbolLinks::Failed("the lookup stopped".into());
            }
        };
        let mut links = Vec::new();
        for (name, hits) in found {
            let Some(last) = symbol_name(&name) else {
                continue;
            };
            let qualifier = qualifier(&name);
            let mut places: Vec<SymbolPlace> = Vec::new();
            let mut truncated = hits.truncated;
            for hit in hits.items {
                let d = &hit.declaration;
                if d.name != last
                    || qualifier.is_some_and(|q| d.container.as_deref() != Some(q))
                    || self.share_path(&hit.path).is_err()
                {
                    continue;
                }
                let place = SymbolPlace {
                    path: hit.path.clone(),
                    line: d.line.saturating_add(1),
                    container: d.container.clone(),
                    kind: d.kind.label(),
                };
                if places.contains(&place) {
                    continue;
                }
                if places.len() >= MAX_CHOICES {
                    truncated = true;
                    break;
                }
                places.push(place);
            }
            places.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
            let link = match places.len() {
                0 => continue,
                1 if !truncated => {
                    let place = places.pop().expect("one");
                    AnswerLink::Symbol {
                        text: name,
                        path: place.path,
                        line: place.line,
                    }
                }
                _ => AnswerLink::Choice {
                    text: name,
                    places,
                    truncated,
                },
            };
            links.push(link);
            if links.len() >= MAX_LINKS {
                break;
            }
        }
        SymbolLinks::Ready(links)
    }
}

/// The last segment of a name written in an answer, when it can be a
/// symbol: `Config::load()` gives `load`.
pub(crate) fn symbol_name(name: &str) -> Option<&str> {
    // `evidence:3`, `view:architecture`: references (AW-011), not names.
    if crate::ai_references::is_reference(name) {
        return None;
    }
    let last = name
        .rsplit(['.', ':'])
        .find(|s| !s.is_empty())?
        .trim_end_matches("()");
    (!last.is_empty()
        && last
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$'))
    .then_some(last)
}

/// The segment before the last: `Config` in `Config::load`, `a.b` gives `a`.
fn qualifier(name: &str) -> Option<&str> {
    let trimmed = name.trim_end_matches("()");
    let cut = trimmed.rfind(['.', ':'])?;
    trimmed[..cut].rsplit(['.', ':']).find(|s| !s.is_empty())
}

/// Names written in single backticks (not code fences), bounded.
pub(crate) fn backticked(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        if let Some(fenced) = after.strip_prefix("``") {
            // A fence: skip to its end.
            match fenced.find("```") {
                Some(end) => rest = &fenced[end + 3..],
                None => break,
            }
            continue;
        }
        let Some(end) = after.find('`') else { break };
        let name = after[..end].trim();
        if !name.is_empty() && name.len() <= 200 && !name.contains(char::is_whitespace) {
            out.push(name);
        }
        rest = &after[end + 1..];
        if out.len() >= MAX_LINKS {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{backticked, qualifier, symbol_name};

    #[test]
    fn names_and_qualifiers() {
        assert_eq!(symbol_name("Config::load()"), Some("load"));
        assert_eq!(qualifier("Config::load()"), Some("Config"));
        assert_eq!(qualifier("app.Config.load"), Some("Config"));
        assert_eq!(qualifier("load"), None);
        assert_eq!(symbol_name("a-b"), None);
    }

    #[test]
    fn backticked_names_skip_fences_and_phrases() {
        assert_eq!(
            backticked("call `load` then `Config::save()`, not `two words`\n```\n`x`\n```\n`y`"),
            ["load", "Config::save()", "y"]
        );
    }
}
