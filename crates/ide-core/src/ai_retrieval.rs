//! Index-first context retrieval for AI requests (P4-033).
//!
//! Given a question, [`Ide::request_context_suggestions`] picks the names
//! it mentions (backticked names first, then identifier-shaped words such
//! as `parse_config` or `CartService`, then plain words) and looks each up
//! in the symbol index (P4-006) on a worker. The answer is a ranked list of
//! declarations the person may add to the request as
//! [`ContextRequest::Declaration`] items; nothing is attached or sent on
//! its own, and the request preview lists every item with its source and
//! class before sending.
//!
//! What it does not do: no language server is started or asked, no
//! embedding or vector index is built, and nothing runs while the person
//! does not ask. Files that may not be shared (sharing off for the root,
//! `[ai] exclude`, ignored, secret) are never offered. The suggestions are
//! derived (the index reads syntax; a name match is not a meaning match)
//! and labelled so. The answer carries the index's state when it was
//! asked and is refused as stale once that changed.
//!
//! Bounds: [`MAX_TERMS`] names per question, the index's own lookup limit
//! per name, [`MAX_SUGGESTIONS`] suggestions, one worker per lookup, and a
//! one-slot channel. Dropping the lookup cancels the worker.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crossbeam_channel::{Receiver, bounded};
use ide_ai::host::ContextRequest;

use crate::Ide;
use crate::ai_links::{LinkStamp, backticked, symbol_name};
use crate::indexing::declarations::{DeclarationHits, MatchRank};

/// Names looked up for one question, at most.
pub const MAX_TERMS: usize = 8;
/// Suggestions offered, at most.
pub const MAX_SUGGESTIONS: usize = 12;
/// Longest question read, in characters.
const MAX_QUESTION_CHARS: usize = 8 * 1024;
/// Shortest plain word looked up.
const MIN_WORD_CHARS: usize = 4;

/// Words too common to name a declaration usefully.
const STOP_WORDS: &[&str] = &[
    "about", "after", "again", "also", "because", "been", "before", "being", "below", "between",
    "both", "call", "called", "calls", "could", "does", "doing", "done", "each", "every",
    "explain", "file", "files", "find", "from", "function", "have", "here", "into", "just", "like",
    "make", "method", "more", "most", "much", "need", "only", "other", "over", "show", "should",
    "some", "such", "than", "that", "their", "them", "then", "there", "these", "they", "this",
    "those", "through", "used", "uses", "using", "very", "want", "what", "when", "where", "which",
    "while", "with", "work", "works", "would", "your", "code", "test", "tests",
];

/// How a name came from the question, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TermKind {
    /// Written in backticks.
    Quoted,
    /// Shaped like an identifier: `snake_case`, `camelCase`, `Pascal`
    /// with an inner capital, `a::b`, `a.b`.
    Identifier,
    /// A plain word.
    Word,
}

/// A name looked up for a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    pub text: String,
    pub kind: TermKind,
}

/// The names of `question` to look up, best first, at most [`MAX_TERMS`].
pub fn question_terms(question: &str) -> Vec<Term> {
    let question = match question.char_indices().nth(MAX_QUESTION_CHARS) {
        Some((end, _)) => &question[..end],
        None => question,
    };
    let mut out: Vec<Term> = Vec::new();
    let push = |text: &str, kind: TermKind, out: &mut Vec<Term>| {
        if out.len() < MAX_TERMS && !out.iter().any(|t| t.text.eq_ignore_ascii_case(text)) {
            out.push(Term {
                text: text.to_owned(),
                kind,
            });
        }
    };
    for name in backticked(question) {
        if let Some(last) = symbol_name(name) {
            push(last, TermKind::Quoted, &mut out);
        }
    }
    let words: Vec<&str> = question
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':' || c == '.'))
        .map(|w| w.trim_matches(['.', ':']))
        .filter(|w| !w.is_empty())
        .collect();
    for w in &words {
        let identifier = w.contains('_')
            || w.contains("::")
            || (w.contains('.') && !w.ends_with('.'))
            || w.chars().skip(1).any(char::is_uppercase);
        if identifier && let Some(last) = symbol_name(w) {
            push(last, TermKind::Identifier, &mut out);
        }
    }
    for w in &words {
        let lower = w.to_lowercase();
        if w.chars().count() >= MIN_WORD_CHARS
            && w.chars().all(|c| c.is_alphanumeric())
            && !w.chars().all(|c| c.is_ascii_digit())
            && !STOP_WORDS.contains(&lower.as_str())
        {
            push(w, TermKind::Word, &mut out);
        }
    }
    out
}

/// One declaration offered for a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextSuggestion {
    pub name: String,
    /// `function`, `struct`, … from syntax.
    pub kind: &'static str,
    pub container: Option<String>,
    pub path: PathBuf,
    /// As shown to the person (root label and relative path).
    pub shown: String,
    /// 1-based line of the name.
    pub line: u32,
    /// Why it was chosen: "named `total` in the question".
    pub reason: String,
    pub score: u32,
}

impl ContextSuggestion {
    /// The context request that shares this declaration's lines.
    pub fn request(&self) -> ContextRequest {
        ContextRequest::Declaration {
            path: self.path.clone(),
            line: self.line,
            name: self.name.clone(),
        }
    }
}

/// A suggestion lookup for one question, held by the caller; dropping it
/// cancels the worker.
#[derive(Debug)]
pub struct ContextLookup {
    question: String,
    stamp: LinkStamp,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<Vec<(Term, DeclarationHits)>, String>>,
}

impl ContextLookup {
    pub fn question(&self) -> &str {
        &self.question
    }
}

impl Drop for ContextLookup {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Where a suggestion lookup is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextSuggestions {
    Pending,
    /// Ranked, best first; may be empty.
    Ready(Vec<ContextSuggestion>),
    /// The index, the folders, the permissions or a document changed
    /// since it was asked: ask again.
    Stale,
    Failed(String),
}

fn rank_score(rank: MatchRank) -> Option<u32> {
    match rank {
        MatchRank::Exact => Some(40),
        MatchRank::ExactIgnoringCase => Some(30),
        MatchRank::Prefix => Some(10),
        MatchRank::Substring | MatchRank::Subsequence => None,
    }
}

fn term_score(kind: TermKind) -> u32 {
    match kind {
        TermKind::Quoted => 60,
        TermKind::Identifier => 40,
        TermKind::Word => 0,
    }
}

impl Ide {
    /// Look up the names of `question` in the symbol index, on a worker.
    /// `Err` says why nothing can be suggested (the index is off, the
    /// question names nothing).
    pub fn request_context_suggestions(&self, question: &str) -> Result<ContextLookup, String> {
        if self.roots().is_empty() {
            return Err("open a folder first".into());
        }
        let terms = question_terms(question);
        if terms.is_empty() {
            return Err("the question names nothing to look up".into());
        }
        self.start_lookup(question, terms)
    }

    /// Look up one declaration name (an agent tool's query): exact,
    /// case-insensitive and prefix matches, ranked as a quoted name.
    pub fn request_declarations(&self, name: &str) -> Result<ContextLookup, String> {
        if self.roots().is_empty() {
            return Err("open a folder first".into());
        }
        let last = symbol_name(name.trim())
            .ok_or_else(|| format!("`{name}` is not a declaration name"))?;
        let term = Term {
            text: last.to_owned(),
            kind: TermKind::Quoted,
        };
        self.start_lookup(name, vec![term])
    }

    fn start_lookup(&self, question: &str, terms: Vec<Term>) -> Result<ContextLookup, String> {
        let lookups: Vec<_> = terms
            .into_iter()
            .filter_map(|t| {
                let lookup = self.declaration_lookup(&t.text, false)?;
                Some((t, lookup))
            })
            .collect();
        if lookups.is_empty() {
            return Err("the symbol index is off or not ready (search.symbol_index)".into());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = bounded(1);
        let waker = self.waker_handle();
        let stop = Arc::clone(&cancel);
        std::thread::Builder::new()
            .name("ai-context-lookup".into())
            .spawn(move || {
                let mut out = Vec::with_capacity(lookups.len());
                for (term, lookup) in lookups {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    match lookup.run(&stop) {
                        Ok(hits) => out.push((term, hits)),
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
            .map_err(|e| format!("cannot start the lookup: {e}"))?;
        Ok(ContextLookup {
            question: question.to_owned(),
            stamp: self.link_stamp(),
            cancel,
            rx,
        })
    }

    /// The suggestions a [`ContextLookup`] found, once it has. Takes the
    /// answer: call again only after a new request.
    pub fn context_suggestions(&self, lookup: &ContextLookup) -> ContextSuggestions {
        match self.declarations_found(lookup) {
            ContextSuggestions::Ready(mut list) => {
                list.truncate(MAX_SUGGESTIONS);
                ContextSuggestions::Ready(list)
            }
            other => other,
        }
    }

    /// As [`Self::context_suggestions`], with everything that was found.
    pub(crate) fn declarations_found(&self, lookup: &ContextLookup) -> ContextSuggestions {
        if self.link_stamp() != lookup.stamp {
            return ContextSuggestions::Stale;
        }
        let found = match lookup.rx.try_recv() {
            Ok(Ok(found)) => found,
            Ok(Err(e)) => return ContextSuggestions::Failed(e),
            Err(crossbeam_channel::TryRecvError::Empty) => return ContextSuggestions::Pending,
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                return ContextSuggestions::Failed("the lookup stopped".into());
            }
        };
        ContextSuggestions::Ready(self.rank_suggestions(found))
    }

    fn rank_suggestions(&self, found: Vec<(Term, DeclarationHits)>) -> Vec<ContextSuggestion> {
        let mut by_place: HashMap<(PathBuf, u32), ContextSuggestion> = HashMap::new();
        let mut per_file: HashMap<PathBuf, u32> = HashMap::new();
        let mut shareable: HashMap<PathBuf, Option<String>> = HashMap::new();
        for (term, hits) in found {
            // A plain word that names many declarations says little.
            let many = hits
                .items
                .iter()
                .filter(|h| matches!(h.rank, MatchRank::Exact | MatchRank::ExactIgnoringCase))
                .count()
                > 20;
            for hit in hits.items {
                let Some(rank) = rank_score(hit.rank) else {
                    continue;
                };
                if term.kind == TermKind::Word && (rank < 30 || many) {
                    continue;
                }
                let shown = shareable
                    .entry(hit.path.clone())
                    .or_insert_with(|| self.shared_display(&hit.path))
                    .clone();
                let Some(shown) = shown else { continue };
                let d = &hit.declaration;
                let line = d.line.saturating_add(1);
                let score = rank + term_score(term.kind);
                *per_file.entry(hit.path.clone()).or_default() += 1;
                let entry =
                    by_place
                        .entry((hit.path.clone(), line))
                        .or_insert_with(|| ContextSuggestion {
                            name: d.name.clone(),
                            kind: d.kind.label(),
                            container: d.container.clone(),
                            path: hit.path.clone(),
                            shown,
                            line,
                            reason: String::new(),
                            score: 0,
                        });
                if score > entry.score {
                    entry.score = score;
                    entry.reason = match term.kind {
                        TermKind::Quoted => format!("`{}` is quoted in the question", term.text),
                        TermKind::Identifier => format!("the question names `{}`", term.text),
                        TermKind::Word => format!("the question mentions “{}”", term.text),
                    };
                }
            }
        }
        let mut out: Vec<ContextSuggestion> = by_place
            .into_values()
            .map(|mut s| {
                // Files several names lead to are more likely the subject.
                let more = per_file
                    .get(&s.path)
                    .copied()
                    .unwrap_or(1)
                    .saturating_sub(1);
                s.score += 5 * more.min(4);
                s
            })
            .collect();
        out.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.shown.cmp(&b.shown))
                .then(a.line.cmp(&b.line))
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{TermKind, question_terms};

    fn terms(q: &str) -> Vec<(String, TermKind)> {
        question_terms(q)
            .into_iter()
            .map(|t| (t.text, t.kind))
            .collect()
    }

    #[test]
    fn quoted_names_come_first_then_identifiers_then_words() {
        assert_eq!(
            terms(
                "Why does `Cart::total` differ from apply_discount in the OrderService checkout?"
            ),
            vec![
                ("total".into(), TermKind::Quoted),
                ("apply_discount".into(), TermKind::Identifier),
                ("OrderService".into(), TermKind::Identifier),
                ("differ".into(), TermKind::Word),
                ("checkout".into(), TermKind::Word),
            ]
        );
    }

    #[test]
    fn common_words_numbers_and_repeats_are_skipped_and_terms_are_bounded() {
        assert!(terms("what does this code do with 1234 and that").is_empty());
        assert_eq!(terms("parse parse PARSE").len(), 1);
        let many = (0..40)
            .map(|i| format!("name_{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(terms(&many).len(), super::MAX_TERMS);
    }
}
