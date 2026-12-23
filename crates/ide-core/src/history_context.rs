//! History at the point of use (P4-032): for the file and the symbol at
//! the caret, how often and how recently they changed, the revisions
//! that touched the symbol, the files that tend to change with the file,
//! and the review items the revision messages name.
//!
//! Everything goes through the VCS provider contract (history pages,
//! revision details, content, and line-range history where the provider
//! offers [`Capability::LineHistory`]). Nothing is mined in the
//! background: the work starts only when a view asks for the file shown
//! in it, runs on one worker thread with every read bounded, and is
//! cancelled when a newer request replaces it.
//!
//! The symbol's lines are found from the syntax declarations of the file
//! as it is in its newest revision (so a buffer with unsaved or
//! uncommitted edits does not shift them), and are approximate: a
//! declaration runs to the line before the next declaration outside it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

use ide_languages::GrammarId;
use ide_languages::declarations::{Declaration, DeclarationLimits, declarations};
use ide_vcs::{Capability, HistoryFilter, HistoryQuery, HistoryScope, RevisionInfo};

use crate::Ide;
use crate::documents::DocumentId;
use crate::invalidations::Invalidation;

/// Revisions of the file read to count changes.
pub const MAX_FILE_REVISIONS: usize = 500;
/// Revisions of the symbol read.
pub const MAX_SYMBOL_REVISIONS: usize = 200;
/// Revisions whose changed files are read for co-change.
pub const MAX_COCHANGE_REVISIONS: usize = 100;
/// A revision changing more files says little about co-change: skipped.
pub const MAX_COCHANGE_FILES: usize = 50;
/// Files listed as changing together.
pub const MAX_COCHANGES: usize = 15;
/// "Recently" means within this many days.
pub const RECENT_DAYS: i64 = 90;
/// Revisions of the symbol listed (the rest are counted).
pub const MAX_LISTED: usize = 20;

/// A revision as the views show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionLine {
    pub id: String,
    pub short_id: String,
    pub author: String,
    /// Seconds since the Unix epoch.
    pub time: i64,
    pub subject: String,
    /// Review items the message names: label and web address.
    pub reviews: Vec<(String, String)>,
}

/// How often something changed, among the revisions read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Frequency {
    /// Revisions that changed it, among those read.
    pub revisions: usize,
    /// More revisions exist than were read.
    pub capped: bool,
    /// Of those, how many in the last [`RECENT_DAYS`] days.
    pub recent: usize,
    /// The newest one.
    pub last: Option<RevisionLine>,
}

/// The symbol at the caret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolHistory {
    /// "fn total" or "Basket.total".
    pub name: String,
    /// One-based lines in the file's newest revision.
    pub start: u32,
    pub end: u32,
    pub frequency: Frequency,
    /// The newest revisions first, at most [`MAX_LISTED`].
    pub revisions: Vec<RevisionLine>,
}

/// What the symbol part found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SymbolPart {
    Ready(SymbolHistory),
    /// No declaration encloses the caret, or no grammar reads the file.
    NoSymbol,
    /// The declaration is in no revision yet.
    NotCommitted(String),
    /// The provider has no line-range history.
    Unsupported(String),
    Failed(String),
}

/// A file that changed in the same revisions as this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoChange {
    pub path: PathBuf,
    /// Revisions that changed both.
    pub together: usize,
}

/// The whole answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryContext {
    pub path: PathBuf,
    pub provider: String,
    pub file: Frequency,
    pub symbol: SymbolPart,
    pub co_changes: Vec<CoChange>,
    /// Revisions whose changed files were read for co-change.
    pub co_change_revisions: usize,
    /// Of those, skipped for changing more than [`MAX_COCHANGE_FILES`].
    pub co_change_skipped: usize,
    /// Review links come from a detected hosted repository.
    pub reviews_linked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryContextState {
    Computing,
    Ready(Arc<HistoryContext>),
    Failed(String),
}

/// The latest request and its state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryContextView {
    pub path: PathBuf,
    /// The zero-based caret line it was asked for.
    pub line: u32,
    /// The document revision it was asked for.
    pub revision: u64,
    pub state: HistoryContextState,
}

type Answer = (u64, Result<HistoryContext, String>);

#[derive(Debug, Default)]
pub(crate) struct HistoryContextStore {
    view: Option<HistoryContextView>,
    request: u64,
    job: Option<(Receiver<Answer>, Arc<AtomicBool>)>,
}

impl Ide {
    /// Ask for the history context of document `doc` at zero-based line
    /// `line`. Asking again for the same document revision with the
    /// caret still inside the symbol found (or on the same line when none
    /// was) does nothing, so a view may ask every frame while shown.
    pub fn request_history_context(&mut self, doc: DocumentId, line: u32) -> Result<(), String> {
        let d = self.document(doc).ok_or("the document is closed")?;
        if d.untitled {
            return Err("Save the file first".into());
        }
        let path = d.path.clone();
        let revision = d.revision().0;
        if let Some(v) = &self.semantic.history_context.view
            && v.path == path
            && v.revision == revision
        {
            let same = match &v.state {
                HistoryContextState::Ready(c) => match &c.symbol {
                    SymbolPart::Ready(s) => {
                        (s.start..=s.end).contains(&(line + 1)) || v.line == line
                    }
                    _ => v.line == line,
                },
                _ => v.line == line,
            };
            if same {
                return Ok(());
            }
        }
        self.start_history_context(doc, line)
    }

    /// Compute again (after a commit, say).
    pub fn refresh_history_context(&mut self, doc: DocumentId, line: u32) -> Result<(), String> {
        self.start_history_context(doc, line)
    }

    fn start_history_context(&mut self, doc: DocumentId, line: u32) -> Result<(), String> {
        let d = self.document(doc).ok_or("the document is closed")?;
        let path = d.path.clone();
        let revision = d.revision().0;
        let text = d.text.text();
        self.vcs_activate();
        self.cancel_history_context();
        let stop = Arc::new(AtomicBool::new(false));
        let reader = self
            .vcs_history_reader(&path, ide_vcs::Cancel::new())
            .ok_or("No repository with history holds this file")?;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let grammar = crate::indexing::declarations::grammar_extensions(self.languages())
            .into_iter()
            .find(|(e, _)| *e == ext)
            .map(|(_, g)| g);
        let content = self.vcs_revision_reader(&path, true, ide_vcs::Cancel::new());
        let linker = self.hosting_review_linker(reader.root());
        let provider = reader.provider_id().to_owned();
        let store = &mut self.semantic.history_context;
        store.request += 1;
        let request = store.request;
        store.view = Some(HistoryContextView {
            path: path.clone(),
            line,
            revision,
            state: HistoryContextState::Computing,
        });
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = Arc::clone(&self.waker);
        let job = Job {
            path,
            text,
            line,
            grammar,
            reader,
            content,
            linker,
            provider,
            stop: Arc::clone(&stop),
        };
        let spawned = std::thread::Builder::new()
            .name("history-context".into())
            .spawn(move || {
                let _ = tx.send((request, job.run()));
                waker();
            });
        match spawned {
            Ok(_) => {
                self.semantic.history_context.job = Some((rx, stop));
                self.mark(Invalidation::Search);
                Ok(())
            }
            Err(e) => {
                self.semantic.history_context.view = None;
                Err(format!("could not start: {e}"))
            }
        }
    }

    pub fn history_context(&self) -> Option<&HistoryContextView> {
        self.semantic.history_context.view.as_ref()
    }

    /// Stop a running computation; the view keeps what it had.
    pub fn cancel_history_context(&mut self) {
        if let Some((_, stop)) = self.semantic.history_context.job.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn clear_history_context(&mut self) {
        self.cancel_history_context();
        self.semantic.history_context.view = None;
    }

    /// From [`Ide::poll`]: take a finished answer.
    pub(crate) fn history_context_tick(&mut self) {
        let store = &mut self.semantic.history_context;
        let Some((rx, _)) = &store.job else {
            return;
        };
        let (request, answer) = match rx.try_recv() {
            Ok(a) => a,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                store.job = None;
                return;
            }
        };
        store.job = None;
        if request != store.request {
            return;
        }
        if let Some(v) = &mut store.view {
            v.state = match answer {
                Ok(c) => HistoryContextState::Ready(Arc::new(c)),
                Err(e) => HistoryContextState::Failed(e),
            };
        }
        self.mark(Invalidation::Search);
    }
}

type Linker = Option<(
    Arc<dyn ide_hosting::HostingProvider>,
    ide_hosting::HostedRepo,
)>;

struct Job {
    path: PathBuf,
    text: String,
    line: u32,
    grammar: Option<GrammarId>,
    reader: crate::vcs::diff::RevisionReader,
    content: Option<crate::vcs::diff::RevisionReader>,
    linker: Linker,
    provider: String,
    stop: Arc<AtomicBool>,
}

impl Job {
    fn stopped(&self) -> Result<(), String> {
        if self.stop.load(Ordering::Relaxed) {
            Err("cancelled".into())
        } else {
            Ok(())
        }
    }

    fn line_of(&self, r: &RevisionInfo) -> RevisionLine {
        RevisionLine {
            id: r.id.clone(),
            short_id: r.short_id.clone(),
            author: r.author.clone(),
            time: r.time,
            subject: r.subject.clone(),
            reviews: self
                .linker
                .as_ref()
                .map(|(p, repo)| p.review_references(repo, &r.subject))
                .unwrap_or_default(),
        }
    }

    /// Up to `max` revisions of `scope`, newest first; and whether more
    /// exist.
    fn revisions(
        &self,
        scope: HistoryScope,
        max: usize,
    ) -> Result<(Vec<RevisionInfo>, bool), String> {
        let mut out = Vec::new();
        let mut cursor = None;
        loop {
            self.stopped()?;
            let page = self.reader.history(&HistoryQuery {
                scope: scope.clone(),
                filter: HistoryFilter::default(),
                cursor: cursor.take(),
                limit: (max - out.len()).min(ide_vcs::history::MAX_PAGE),
            })?;
            out.extend(page.revisions);
            match page.next {
                Some(next) if out.len() < max => cursor = Some(next),
                Some(_) => return Ok((out, true)),
                None => return Ok((out, false)),
            }
        }
    }

    fn frequency(&self, revisions: &[RevisionInfo], capped: bool) -> Frequency {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        Frequency {
            revisions: revisions.len(),
            capped,
            recent: revisions
                .iter()
                .filter(|r| now - r.time <= RECENT_DAYS * 86_400)
                .count(),
            last: revisions.first().map(|r| self.line_of(r)),
        }
    }

    fn run(self) -> Result<HistoryContext, String> {
        let (file_revisions, capped) = self.revisions(
            HistoryScope::Path {
                path: self.path.clone(),
                is_dir: false,
            },
            MAX_FILE_REVISIONS,
        )?;
        let file = self.frequency(&file_revisions, capped);
        let symbol = match self.symbol(&file_revisions) {
            Ok(s) => s,
            Err(e) if e == "cancelled" => return Err(e),
            Err(e) => SymbolPart::Failed(e),
        };
        // Co-change: the files changed by the file's newest revisions.
        let mut counts: HashMap<PathBuf, usize> = HashMap::new();
        let mut read = 0;
        let mut skipped = 0;
        for r in file_revisions.iter().take(MAX_COCHANGE_REVISIONS) {
            self.stopped()?;
            let Ok((_, changes, truncated)) = self.reader.changes(&r.id) else {
                continue;
            };
            read += 1;
            if truncated || changes.len() > MAX_COCHANGE_FILES {
                skipped += 1;
                continue;
            }
            let here = r.path.as_deref().unwrap_or(&self.path);
            for (path, _) in changes {
                if path != here && path != self.path {
                    *counts.entry(path).or_default() += 1;
                }
            }
        }
        let mut co_changes: Vec<CoChange> = counts
            .into_iter()
            .filter(|(_, n)| *n >= 2)
            .map(|(path, together)| CoChange { path, together })
            .collect();
        co_changes.sort_by(|a, b| b.together.cmp(&a.together).then(a.path.cmp(&b.path)));
        co_changes.truncate(MAX_COCHANGES);
        Ok(HistoryContext {
            path: self.path.clone(),
            provider: self.provider.clone(),
            file,
            symbol,
            co_changes,
            co_change_revisions: read,
            co_change_skipped: skipped,
            reviews_linked: self.linker.is_some(),
        })
    }

    fn symbol(&self, file_revisions: &[RevisionInfo]) -> Result<SymbolPart, String> {
        let Some(grammar) = self.grammar else {
            return Ok(SymbolPart::NoSymbol);
        };
        let limits = DeclarationLimits::default();
        let here = declarations(grammar, &self.text, &limits)
            .map(|d| d.items)
            .unwrap_or_default();
        let lines = self.text.lines().collect::<Vec<_>>();
        let Some(at) = enclosing(&here, &lines, self.line) else {
            return Ok(SymbolPart::NoSymbol);
        };
        let wanted = &here[at];
        let name = display_name(wanted);
        if !self.reader.offers(Capability::LineHistory) {
            return Ok(SymbolPart::Unsupported(format!(
                "{} offers no history of lines",
                self.provider
            )));
        }
        // The lines as they are in the file's newest revision.
        let Some(newest) = file_revisions.first() else {
            return Ok(SymbolPart::NotCommitted(name));
        };
        let committed = self
            .content
            .as_ref()
            .and_then(|c| c.read(newest.path.as_deref().unwrap_or(&self.path), &newest.id));
        let Some(committed) = committed else {
            return Ok(SymbolPart::NotCommitted(name));
        };
        self.stopped()?;
        let there = declarations(grammar, &committed, &limits)
            .map(|d| d.items)
            .unwrap_or_default();
        let committed_lines = committed.lines().collect::<Vec<_>>();
        let Some(index) = there.iter().position(|d| {
            d.name == wanted.name && d.container == wanted.container && d.kind == wanted.kind
        }) else {
            return Ok(SymbolPart::NotCommitted(name));
        };
        let (start, end) = range(&there, &committed_lines, index);
        let (revisions, capped) = self.revisions(
            HistoryScope::Lines {
                path: self.path.clone(),
                start: start + 1,
                end: end + 1,
                name: name.clone(),
            },
            MAX_SYMBOL_REVISIONS,
        )?;
        let frequency = self.frequency(&revisions, capped);
        Ok(SymbolPart::Ready(SymbolHistory {
            name,
            start: start + 1,
            end: end + 1,
            frequency,
            revisions: revisions
                .iter()
                .take(MAX_LISTED)
                .map(|r| self.line_of(r))
                .collect(),
        }))
    }
}

/// "Basket.total" or "total".
fn display_name(d: &Declaration) -> String {
    match &d.container {
        Some(c) => format!("{c}.{}", d.name),
        None => d.name.clone(),
    }
}

/// Zero-based first and last line of declaration `i`: to the line before
/// the next declaration it does not contain, without trailing blank,
/// comment or attribute lines.
pub(crate) fn range(decls: &[Declaration], lines: &[&str], i: usize) -> (u32, u32) {
    let d = &decls[i];
    let next = decls
        .iter()
        .filter(|o| o.line > d.line && o.container.as_deref() != Some(d.name.as_str()))
        .map(|o| o.line)
        .min();
    let last_line = lines.len().saturating_sub(1) as u32;
    let mut end = next.map_or(last_line, |n| n.saturating_sub(1)).max(d.line);
    while end > d.line {
        let t = lines.get(end as usize).map_or("", |l| l.trim());
        let filler = t.is_empty()
            || t.starts_with("//")
            || t.starts_with("#[")
            || t.starts_with('@')
            || t.starts_with("/*")
            || t.starts_with('*');
        if !filler {
            break;
        }
        end -= 1;
    }
    (d.line, end)
}

/// The innermost declaration whose range holds zero-based `line`.
pub(crate) fn enclosing(decls: &[Declaration], lines: &[&str], line: u32) -> Option<usize> {
    (0..decls.len())
        .filter(|&i| {
            let (s, e) = range(decls, lines, i);
            (s..=e).contains(&line)
        })
        .max_by_key(|&i| decls[i].line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decls(text: &str) -> Vec<Declaration> {
        declarations(GrammarId::Rust, text, &DeclarationLimits::default())
            .unwrap()
            .items
    }

    #[test]
    fn a_declaration_runs_to_the_next_one_outside_it() {
        let text = "pub struct Basket {\n    items: Vec<i64>,\n}\n\nimpl Basket {\n    pub fn total(&self) -> i64 {\n        self.items.iter().sum()\n    }\n\n    /// Half.\n    pub fn half(&self) -> i64 {\n        self.total() / 2\n    }\n}\n\nfn free() {}\n";
        let d = decls(text);
        let lines: Vec<&str> = text.lines().collect();
        let total = enclosing(&d, &lines, 6).unwrap();
        assert_eq!(d[total].name, "total");
        // Lines 5..=7: the doc comment of `half` is not part of it.
        assert_eq!(range(&d, &lines, total), (5, 7));
        let half = enclosing(&d, &lines, 11).unwrap();
        assert_eq!(d[half].name, "half");
        assert!(display_name(&d[half]).ends_with("half"));
        assert_eq!(d[enclosing(&d, &lines, 15).unwrap()].name, "free");
    }
}
