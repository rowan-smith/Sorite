//! Background syntax work.
//!
//! The UI thread owns documents; one worker thread owns every parser and
//! syntax tree. The UI posts immutable rope snapshots (cheap clones that
//! share structure) and the coordinates of each edit into a per-document
//! mailbox and never waits. The worker:
//!
//! - creates the tree (compiling the grammar on first use) off the UI thread;
//! - applies edits only when they continue the tree's revision exactly, and
//!   otherwise drops the tree and parses from scratch;
//! - coalesces: when newer text arrives mid-parse, the parse is abandoned and
//!   restarted from the latest snapshot;
//! - queries highlights for a bounded window and publishes only the latest
//!   result per document, tagged with the revision it describes.
//!
//! Everything is bounded: one result slot per document, at most
//! [`SyntaxLimits::max_pending_edits`] edits per mailbox (more means a full
//! reparse), and a cap on window size and span count.
//!
//! A tree is several times the size of its text and can be made again from
//! it, so the trees of documents nobody works in are dropped past
//! [`SyntaxLimits::max_tree_source`] (P4H-007). Nothing else of the document
//! goes: its last highlights stay with the caller, and its next edit, window
//! or question parses it again here.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::thread;
use std::time::{Duration, Instant};

use ide_language_api::embedded::{
    Dropped, EmbeddedLimits, EmbeddedRegion, LiteralCodec, Provenance, RegionSource,
};
use ide_text::Rope;
use tree_sitter::Tree;

use crate::lexical::LexicalLanguage;
use crate::syntax::{GrammarId, HighlightSpan, MAX_SYNTAX_BYTES, SyntaxEdit, SyntaxTree};

/// Identifies a document to the service. Never reused by the caller.
pub type SyntaxDoc = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxLimits {
    /// Edits waiting in one mailbox; beyond this the worker reparses fully.
    pub max_pending_edits: usize,
    /// Largest highlight window, in bytes.
    pub max_window_bytes: usize,
    /// Most spans returned for one window; the rest is left unstyled.
    pub max_spans: usize,
    /// Text whose trees are kept, in bytes over all documents. Past it the
    /// trees used longest ago go until three quarters are left, so one more
    /// document does not drop one each time.
    pub max_tree_source: usize,
    /// Trees kept whatever their size: the documents a person has beside
    /// each other or goes back and forth between.
    pub min_trees: usize,
}

impl Default for SyntaxLimits {
    fn default() -> Self {
        Self {
            max_pending_edits: 1024,
            max_window_bytes: 256 * 1024,
            max_spans: 20_000,
            max_tree_source: 256 * 1024,
            min_trees: 4,
        }
    }
}

/// Highlights for one window of one revision.
#[derive(Debug, Clone)]
pub struct Highlights {
    pub revision: u64,
    /// Bytes of that revision the spans cover.
    pub window: Range<usize>,
    pub spans: Arc<Vec<HighlightSpan>>,
    /// More spans existed than [`SyntaxLimits::max_spans`].
    pub truncated: bool,
}

/// How a document's string literals are read for embedded regions
/// (ADR 0096): the host language's codec and who contributed it.
#[derive(Debug, Clone)]
pub struct LiteralsSpec {
    pub codec: Arc<dyn LiteralCodec>,
    pub contributor: String,
    pub activation: u64,
}

/// A document's annotated embedded regions at one revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionSet {
    pub revision: u64,
    pub regions: Vec<EmbeddedRegion>,
    pub dropped: Dropped,
}

/// Most enclosing ranges answered per asked range (P4-023).
pub const MAX_ENCLOSING: usize = 64;
/// Most ranges one question may ask about (one per caret).
pub const MAX_RANGE_QUERIES: usize = 256;

/// The syntax nodes around some byte ranges of one revision: for each
/// asked range, the larger node ranges that contain it, innermost first
/// ([`SyntaxService::request_enclosing`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enclosing {
    pub revision: u64,
    pub asked: Vec<Range<usize>>,
    pub chains: Vec<Vec<Range<usize>>>,
}

/// The block around a line of one revision ([`SyntaxService::request_block`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockAnswer {
    pub asked: BlockQuestion,
    pub block: Option<crate::syntax::Block>,
}

/// What [`SyntaxService::request_block`] is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockQuestion {
    pub revision: u64,
    pub line: usize,
    pub tab_size: u32,
}

/// The syntax folds of one revision ([`SyntaxService::request_folds`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldsAnswer {
    pub revision: u64,
    pub folds: crate::syntax::SyntaxFolds,
}

/// Latest state the worker reports for a document.
#[derive(Debug, Clone)]
pub enum SyntaxUpdate {
    Highlights {
        highlights: Highlights,
        has_tree: bool,
        parse_time: Option<Duration>,
        /// Embedded regions at `highlights.revision`, for a document
        /// with a [`LiteralsSpec`] (`None` otherwise).
        regions: Option<Arc<RegionSet>>,
    },
    /// The grammar could not be loaded; the document renders plain.
    Failed(String),
}

struct Mailbox {
    grammar: GrammarId,
    snapshot: Rope,
    revision: u64,
    /// Edits from `edits_from` up to `revision`, in order.
    edits: Vec<SyntaxEdit>,
    edits_from: u64,
    /// Edits were dropped (overflow): the worker must parse from scratch.
    gap: bool,
    window: Range<usize>,
    dirty: bool,
    closed: bool,
    /// Latest revision posted, read by an in-flight parse to abandon it.
    latest: Arc<AtomicU64>,
    literals: Option<LiteralsSpec>,
    /// Ranges asked about at a revision, until answered.
    enclosing: Option<(u64, Vec<Range<usize>>)>,
    /// Revision whose folds were asked for, until answered.
    folds: Option<u64>,
    /// The line whose block was asked for, until answered.
    block: Option<BlockQuestion>,
}

#[derive(Default)]
struct State {
    docs: HashMap<SyntaxDoc, Mailbox>,
    results: HashMap<SyntaxDoc, SyntaxUpdate>,
    enclosing: HashMap<SyntaxDoc, Enclosing>,
    folds: HashMap<SyntaxDoc, FoldsAnswer>,
    blocks: HashMap<SyntaxDoc, BlockAnswer>,
    /// Languages coloured by a lexer inside other languages.
    lexical: Arc<Vec<LexicalLanguage>>,
    shutdown: bool,
    busy: bool,
    /// Trees the worker holds and trees it dropped to keep to the limit.
    trees: TreeCounts,
    /// The trees the worker holds, for others to read, each with the text
    /// it describes. One goes with the worker's own.
    parsed: HashMap<SyntaxDoc, Parsed>,
}

/// A tree and the text it was made from.
struct Parsed {
    grammar: GrammarId,
    text: Rope,
    tree: Tree,
}

/// The syntax trees of open documents, for work elsewhere that would parse
/// the same text again (P4H-009). A tree is found by its grammar and its
/// text, never by a path or a revision, so it cannot be one of another
/// text. Without a service, or for a text nobody has open, there is none.
#[derive(Clone, Default)]
pub struct SyntaxTrees(Weak<Shared>);

impl std::fmt::Debug for SyntaxTrees {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyntaxTrees").finish_non_exhaustive()
    }
}

impl SyntaxTrees {
    /// The tree of `text` read as `grammar`, if a document has it now. None
    /// where the text has a syntax error: how a parser goes on after one can
    /// depend on the edits that led there, and what is read here has to be
    /// what the text alone says.
    pub(crate) fn of(&self, grammar: GrammarId, text: &str) -> Option<Tree> {
        let shared = self.0.upgrade()?;
        // Compared outside the lock, which the owner of the documents needs.
        let same_length: Vec<(Rope, Tree)> = lock(&shared)
            .parsed
            .values()
            .filter(|p| p.grammar == grammar && p.text.len_bytes() == text.len())
            .filter(|p| !p.tree.root_node().has_error())
            .map(|p| (p.text.clone(), p.tree.clone()))
            .collect();
        same_length
            .into_iter()
            .find_map(|(rope, tree)| (rope == *text).then_some(tree))
    }
}

/// The syntax trees in memory ([`SyntaxService::tree_counts`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TreeCounts {
    pub held: usize,
    /// Bytes of text the held trees describe.
    pub source: usize,
    /// Dropped since the service started, although the document is open.
    pub dropped: u64,
}

struct Shared {
    state: Mutex<State>,
    work: Condvar,
    idle: Condvar,
    limits: SyntaxLimits,
    waker: Arc<dyn Fn() + Send + Sync>,
}

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared.state.lock().unwrap_or_else(|p| p.into_inner())
}

pub struct SyntaxService {
    shared: Arc<Shared>,
    worker: Option<thread::JoinHandle<()>>,
}

impl std::fmt::Debug for SyntaxService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyntaxService").finish_non_exhaustive()
    }
}

impl SyntaxService {
    /// Start the worker. `waker` is called (from the worker) whenever new
    /// results can be taken.
    pub fn new(limits: SyntaxLimits, waker: Arc<dyn Fn() + Send + Sync>) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            work: Condvar::new(),
            idle: Condvar::new(),
            limits,
            waker,
        });
        let worker = thread::Builder::new()
            .name("syntax".into())
            .spawn({
                let shared = Arc::clone(&shared);
                move || worker_loop(&shared)
            })
            .map_err(|err| log::error!("could not start the syntax worker: {err}"))
            .ok();
        Self { shared, worker }
    }

    /// False if the worker thread could not be started; callers then show
    /// documents without syntax colouring.
    pub fn is_available(&self) -> bool {
        self.worker.is_some()
    }

    /// Start tracking a document at `revision`.
    pub fn open(
        &self,
        doc: SyntaxDoc,
        grammar: GrammarId,
        revision: u64,
        snapshot: Rope,
        window: Range<usize>,
    ) {
        let mut state = lock(&self.shared);
        state.results.remove(&doc);
        state.docs.insert(
            doc,
            Mailbox {
                grammar,
                snapshot,
                revision,
                edits: Vec::new(),
                edits_from: revision,
                gap: true,
                window: self.clamp_window(window),
                dirty: true,
                closed: false,
                latest: Arc::new(AtomicU64::new(revision)),
                literals: None,
                enclosing: None,
                folds: None,
                block: None,
            },
        );
        drop(state);
        self.shared.work.notify_one();
    }

    /// Record edits that took the document from `from` to `revision`
    /// (whose text is `snapshot`). Never blocks on parsing.
    pub fn update(
        &self,
        doc: SyntaxDoc,
        from: u64,
        revision: u64,
        edits: impl IntoIterator<Item = SyntaxEdit>,
        snapshot: Rope,
    ) {
        let limit = self.shared.limits.max_pending_edits;
        let mut state = lock(&self.shared);
        let Some(mailbox) = state.docs.get_mut(&doc) else {
            return;
        };
        if mailbox.revision != from {
            mailbox.gap = true; // a revision was skipped
        }
        if !mailbox.gap {
            mailbox.edits.extend(edits);
            if mailbox.edits.len() > limit {
                mailbox.gap = true;
            }
        }
        if mailbox.gap {
            mailbox.edits.clear();
        }
        mailbox.revision = revision;
        mailbox.snapshot = snapshot;
        mailbox.dirty = true;
        mailbox.latest.store(revision, Ordering::SeqCst);
        drop(state);
        self.shared.work.notify_one();
    }

    /// Ask for highlights covering `window` (bytes of the current revision).
    /// Cheap if that window was already requested.
    pub fn request_window(&self, doc: SyntaxDoc, window: Range<usize>) {
        let window = self.clamp_window(window);
        let mut state = lock(&self.shared);
        let Some(mailbox) = state.docs.get_mut(&doc) else {
            return;
        };
        if mailbox.window == window {
            return;
        }
        mailbox.window = window;
        mailbox.dirty = true;
        drop(state);
        self.shared.work.notify_one();
    }

    /// Read the document's string literals with `spec` for embedded
    /// regions (or stop, with `None`). Regions are found on the worker
    /// after each parse and reported with the highlights.
    pub fn set_literals(&self, doc: SyntaxDoc, spec: Option<LiteralsSpec>) {
        let mut state = lock(&self.shared);
        let Some(mailbox) = state.docs.get_mut(&doc) else {
            return;
        };
        mailbox.literals = spec;
        mailbox.dirty = true;
        drop(state);
        self.shared.work.notify_one();
    }

    /// The languages to colour with a lexer where they stand inside other
    /// languages (annotated literals, Markdown fences). Documents are
    /// coloured again when the set or its settings changed.
    pub fn set_lexical(&self, languages: Vec<LexicalLanguage>) {
        let mut state = lock(&self.shared);
        if *state.lexical == languages {
            return;
        }
        state.lexical = Arc::new(languages);
        for mailbox in state.docs.values_mut() {
            mailbox.dirty = true;
        }
        drop(state);
        self.shared.work.notify_one();
    }

    /// Ask for the syntax nodes around `ranges` (bytes of `revision`),
    /// answered after the next parse of that revision through
    /// [`Self::take_enclosing`]; a newer revision drops the question.
    /// At most [`MAX_RANGE_QUERIES`] ranges; a newer question replaces an
    /// unanswered one.
    pub fn request_enclosing(&self, doc: SyntaxDoc, revision: u64, mut ranges: Vec<Range<usize>>) {
        ranges.truncate(MAX_RANGE_QUERIES);
        let mut state = lock(&self.shared);
        let Some(mailbox) = state.docs.get_mut(&doc) else {
            return;
        };
        mailbox.enclosing = Some((revision, ranges));
        mailbox.dirty = true;
        drop(state);
        self.shared.work.notify_one();
    }

    /// Ask for the folds of `revision` ([`crate::SyntaxTree::folds`]),
    /// answered after the next parse of that revision through
    /// [`Self::take_folds`]; a newer revision drops the question.
    pub fn request_folds(&self, doc: SyntaxDoc, revision: u64) {
        let mut state = lock(&self.shared);
        let Some(mailbox) = state.docs.get_mut(&doc) else {
            return;
        };
        mailbox.folds = Some(revision);
        mailbox.dirty = true;
        drop(state);
        self.shared.work.notify_one();
    }

    /// Ask for the block around a line ([`crate::SyntaxTree::block_around`]),
    /// answered after the next parse of that revision through
    /// [`Self::take_blocks`]; a newer revision drops the question and a
    /// newer question replaces an unanswered one.
    pub fn request_block(&self, doc: SyntaxDoc, question: BlockQuestion) {
        let mut state = lock(&self.shared);
        let Some(mailbox) = state.docs.get_mut(&doc) else {
            return;
        };
        mailbox.block = Some(question);
        mailbox.dirty = true;
        drop(state);
        self.shared.work.notify_one();
    }

    /// Take the answers to [`Self::request_block`].
    pub fn take_blocks(&self) -> Vec<(SyntaxDoc, BlockAnswer)> {
        lock(&self.shared).blocks.drain().collect()
    }

    /// Take the answers to [`Self::request_folds`].
    pub fn take_folds(&self) -> Vec<(SyntaxDoc, FoldsAnswer)> {
        lock(&self.shared).folds.drain().collect()
    }

    /// Take the answers to [`Self::request_enclosing`].
    pub fn take_enclosing(&self) -> Vec<(SyntaxDoc, Enclosing)> {
        lock(&self.shared).enclosing.drain().collect()
    }

    /// Stop tracking a document; its tree is dropped by the worker.
    pub fn close(&self, doc: SyntaxDoc) {
        let mut state = lock(&self.shared);
        state.results.remove(&doc);
        state.enclosing.remove(&doc);
        state.folds.remove(&doc);
        state.blocks.remove(&doc);
        if let Some(mailbox) = state.docs.get_mut(&doc) {
            mailbox.closed = true;
            mailbox.dirty = true;
            mailbox.latest.store(u64::MAX, Ordering::SeqCst);
        }
        drop(state);
        self.shared.work.notify_one();
    }

    /// The trees of the open documents, for work on other threads.
    pub fn trees(&self) -> SyntaxTrees {
        SyntaxTrees(Arc::downgrade(&self.shared))
    }

    /// How many trees are in memory, and how many were dropped.
    pub fn tree_counts(&self) -> TreeCounts {
        lock(&self.shared).trees
    }

    /// Take the latest update per document.
    pub fn take_updates(&self) -> Vec<(SyntaxDoc, SyntaxUpdate)> {
        lock(&self.shared).results.drain().collect()
    }

    /// Block until the worker has nothing left to do (tests and headless
    /// use). Returns `false` on timeout.
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = lock(&self.shared);
        loop {
            if !state.busy && state.docs.values().all(|m| !m.dirty) {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            state = self
                .shared
                .idle
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }

    fn clamp_window(&self, window: Range<usize>) -> Range<usize> {
        let end = window.end.min(
            window
                .start
                .saturating_add(self.shared.limits.max_window_bytes),
        );
        window.start..end.max(window.start)
    }
}

impl Drop for SyntaxService {
    fn drop(&mut self) {
        lock(&self.shared).shutdown = true;
        self.shared.work.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// What the worker takes out of a mailbox for one round.
struct Job {
    doc: SyntaxDoc,
    grammar: GrammarId,
    snapshot: Rope,
    revision: u64,
    edits: Vec<SyntaxEdit>,
    edits_from: u64,
    gap: bool,
    window: Range<usize>,
    closed: bool,
    latest: Arc<AtomicU64>,
    literals: Option<LiteralsSpec>,
    lexical: Arc<Vec<LexicalLanguage>>,
    enclosing: Option<(u64, Vec<Range<usize>>)>,
    folds: Option<u64>,
    block: Option<BlockQuestion>,
}

struct WorkerDoc {
    tree: SyntaxTree,
    /// Revision the (edited) tree corresponds to.
    revision: u64,
    /// Regions found for a revision, and the contributor and activation
    /// they were found with.
    regions: Option<(Arc<RegionSet>, String, u64)>,
    /// Bytes of the text, and the round the tree was last used in.
    source: usize,
    used: u64,
}

/// Drop the trees used longest ago once they are over the limit.
fn trim_trees(trees: &mut HashMap<SyntaxDoc, WorkerDoc>, limits: &SyntaxLimits) -> u64 {
    let mut held: usize = trees.values().map(|t| t.source).sum();
    if held <= limits.max_tree_source || trees.len() <= limits.min_trees {
        return 0;
    }
    let mut oldest: Vec<(u64, SyntaxDoc)> = trees.iter().map(|(id, t)| (t.used, *id)).collect();
    oldest.sort_unstable();
    oldest.truncate(trees.len() - limits.min_trees);
    let mut dropped = 0;
    for (_, id) in oldest {
        if held <= limits.max_tree_source / 4 * 3 {
            break;
        }
        if let Some(tree) = trees.remove(&id) {
            held -= tree.source;
            dropped += 1;
        }
    }
    dropped
}

fn take_job(state: &mut State) -> Option<Job> {
    // Lowest id first is deterministic; each document has at most one
    // mailbox entry, so a busy document cannot queue unbounded work.
    let doc = state
        .docs
        .iter()
        .filter(|(_, m)| m.dirty)
        .map(|(id, _)| *id)
        .min()?;
    let lexical = Arc::clone(&state.lexical);
    let mailbox = state.docs.get_mut(&doc)?;
    mailbox.dirty = false;
    // Its tree is about to change or to be made from the start.
    if mailbox.gap || !mailbox.edits.is_empty() || mailbox.closed {
        state.parsed.remove(&doc);
    }
    let job = Job {
        doc,
        grammar: mailbox.grammar,
        snapshot: mailbox.snapshot.clone(),
        revision: mailbox.revision,
        edits: std::mem::take(&mut mailbox.edits),
        edits_from: mailbox.edits_from,
        gap: std::mem::replace(&mut mailbox.gap, false),
        window: mailbox.window.clone(),
        closed: mailbox.closed,
        latest: Arc::clone(&mailbox.latest),
        literals: mailbox.literals.clone(),
        lexical,
        enclosing: mailbox.enclosing.take(),
        folds: mailbox.folds.take(),
        block: mailbox.block.take(),
    };
    mailbox.edits_from = mailbox.revision;
    if job.closed {
        state.docs.remove(&doc);
        state.results.remove(&doc);
    }
    Some(job)
}

fn worker_loop(shared: &Shared) {
    let mut trees: HashMap<SyntaxDoc, WorkerDoc> = HashMap::new();
    let mut round = 0;
    loop {
        let job = {
            let mut state = lock(shared);
            loop {
                if state.shutdown {
                    return;
                }
                if let Some(job) = take_job(&mut state) {
                    state.busy = true;
                    break job;
                }
                state.busy = false;
                shared.idle.notify_all();
                state = shared.work.wait(state).unwrap_or_else(|p| p.into_inner());
            }
        };
        let update = run_job(shared, &mut trees, job.doc, &job);
        let enclosing = job.enclosing.as_ref().and_then(|(revision, asked)| {
            let entry = trees.get(&job.doc)?;
            (*revision == entry.revision && !entry.tree.is_stale()).then(|| Enclosing {
                revision: *revision,
                asked: asked.clone(),
                chains: asked
                    .iter()
                    .map(|r| entry.tree.enclosing_ranges(r.clone(), MAX_ENCLOSING))
                    .collect(),
            })
        });
        let folds = job.folds.and_then(|revision| {
            let entry = trees.get(&job.doc)?;
            (revision == entry.revision && !entry.tree.is_stale()).then(|| FoldsAnswer {
                revision,
                folds: entry.tree.folds(&job.snapshot),
            })
        });
        let block = job.block.and_then(|asked| {
            let entry = trees.get(&job.doc)?;
            (asked.revision == entry.revision && !entry.tree.is_stale()).then(|| BlockAnswer {
                asked,
                block: entry
                    .tree
                    .block_around(&job.snapshot, asked.line, asked.tab_size),
            })
        });
        round += 1;
        if let Some(entry) = trees.get_mut(&job.doc) {
            entry.used = round;
            entry.source = job.snapshot.len_bytes();
        }
        let dropped = trim_trees(&mut trees, &shared.limits);
        let mut state = lock(shared);
        state.trees = TreeCounts {
            held: trees.len(),
            source: trees.values().map(|t| t.source).sum(),
            dropped: state.trees.dropped + dropped,
        };
        // A document closed (or reopened) while this job ran must not
        // receive its result.
        let current = state
            .docs
            .get(&job.doc)
            .is_some_and(|m| !m.closed && Arc::ptr_eq(&m.latest, &job.latest));
        let State { parsed, .. } = &mut *state;
        parsed.retain(|id, _| *id != job.doc && trees.contains_key(id));
        if current && let Some(tree) = trees.get(&job.doc).and_then(|t| t.tree.current()) {
            let text = job.snapshot.clone();
            let grammar = job.grammar;
            parsed.insert(
                job.doc,
                Parsed {
                    grammar,
                    text,
                    tree,
                },
            );
        }
        if let Some(answer) = enclosing
            && current
        {
            state.enclosing.insert(job.doc, answer);
        } else if let Some(asked) = job.enclosing.clone()
            && current
            && update.is_none()
            && let Some(mailbox) = state.docs.get_mut(&job.doc)
            && mailbox.enclosing.is_none()
        {
            // Superseded before it was answered: asked again with the
            // next round (the question names its revision, so an older
            // one is dropped there).
            mailbox.enclosing = Some(asked);
        }
        if let Some(answer) = folds
            && current
        {
            state.folds.insert(job.doc, answer);
        } else if let Some(asked) = job.folds
            && current
            && update.is_none()
            && let Some(mailbox) = state.docs.get_mut(&job.doc)
            && mailbox.folds.is_none()
        {
            mailbox.folds = Some(asked);
        }
        if let Some(answer) = block
            && current
        {
            state.blocks.insert(job.doc, answer);
        } else if let Some(asked) = job.block
            && current
            && update.is_none()
            && let Some(mailbox) = state.docs.get_mut(&job.doc)
            && mailbox.block.is_none()
        {
            mailbox.block = Some(asked);
        }
        let answered = state.enclosing.contains_key(&job.doc)
            || state.folds.contains_key(&job.doc)
            || state.blocks.contains_key(&job.doc);
        if let Some(update) = update
            && current
        {
            state.results.insert(job.doc, update);
            drop(state);
            (shared.waker)();
        } else if answered {
            drop(state);
            (shared.waker)();
        }
    }
}

fn run_job(
    shared: &Shared,
    trees: &mut HashMap<SyntaxDoc, WorkerDoc>,
    doc: SyntaxDoc,
    job: &Job,
) -> Option<SyntaxUpdate> {
    if job.closed {
        trees.remove(&doc);
        return None;
    }
    // Reopened with another grammar (Save As to another language).
    if trees
        .get(&doc)
        .is_some_and(|d| d.tree.grammar() != job.grammar)
    {
        trees.remove(&doc);
    }
    let entry = match trees.entry(doc) {
        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
        std::collections::hash_map::Entry::Vacant(v) => match SyntaxTree::new(job.grammar) {
            Ok(tree) => v.insert(WorkerDoc {
                tree,
                revision: job.revision,
                regions: None,
                source: 0,
                used: 0,
            }),
            Err(err) => return Some(SyntaxUpdate::Failed(err.to_string())),
        },
    };
    // Apply edits only if they continue the tree exactly.
    if job.gap || job.edits_from != entry.revision {
        entry.tree.reset();
    } else {
        for edit in &job.edits {
            entry.tree.apply_edit(edit);
        }
    }
    entry.revision = job.revision;

    let parsed = if job.snapshot.len_bytes() > MAX_SYNTAX_BYTES {
        entry.tree.reset();
        true
    } else {
        let latest = &job.latest;
        let revision = job.revision;
        entry
            .tree
            .parse_until(&job.snapshot, &|| latest.load(Ordering::SeqCst) != revision)
    };
    if !parsed {
        // Superseded: newer text is already in the mailbox, which is
        // marked dirty, so the next round continues from this edited tree.
        return None;
    }
    let window = job.window.start.min(job.snapshot.len_bytes())
        ..job.window.end.min(job.snapshot.len_bytes());
    let regions = job.literals.as_ref().map(|spec| {
        let fresh = entry
            .regions
            .as_ref()
            .is_some_and(|(set, who, generation)| {
                set.revision == job.revision
                    && *who == spec.contributor
                    && *generation == spec.activation
            });
        if !fresh {
            let provenance = Provenance {
                source: RegionSource::Annotation,
                contributor: spec.contributor.clone(),
                activation: spec.activation,
                host_revision: job.revision,
            };
            let (regions, dropped) = entry.tree.annotated_regions(
                &job.snapshot,
                &*spec.codec,
                &provenance,
                &EmbeddedLimits::DEFAULT,
            );
            entry.regions = Some((
                Arc::new(RegionSet {
                    revision: job.revision,
                    regions,
                    dropped,
                }),
                spec.contributor.clone(),
                spec.activation,
            ));
        }
        Arc::clone(&entry.regions.as_ref().expect("set above").0)
    });
    if job.literals.is_none() {
        entry.regions = None;
    }
    // Annotated regions are highlighted in their own language (ADR 0096).
    let embedded = regions.as_ref().map_or(&[][..], |set| &set.regions[..]);
    let mut spans =
        entry
            .tree
            .highlights_with_regions(&job.snapshot, window.clone(), embedded, &job.lexical);
    let truncated = spans.len() > shared.limits.max_spans;
    spans.truncate(shared.limits.max_spans);
    // Kept for as long as the document is open.
    spans.shrink_to_fit();
    Some(SyntaxUpdate::Highlights {
        highlights: Highlights {
            revision: job.revision,
            window,
            spans: Arc::new(spans),
            truncated,
        },
        has_tree: entry.tree.has_tree(),
        parse_time: entry.tree.last_parse_duration(),
        regions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HighlightClass;
    use ide_text::{Document, EditCommand, Selection};

    fn new_service() -> SyntaxService {
        SyntaxService::new(SyntaxLimits::default(), Arc::new(|| {}))
    }

    fn latest(service: &SyntaxService, doc: SyntaxDoc) -> Highlights {
        assert!(service.wait_idle(Duration::from_secs(10)));
        let updates = service.take_updates();
        let (_, update) = updates
            .into_iter()
            .find(|(d, _)| *d == doc)
            .expect("an update");
        match update {
            SyntaxUpdate::Highlights { highlights, .. } => highlights,
            SyntaxUpdate::Failed(err) => panic!("{err}"),
        }
    }

    fn type_at(doc: &mut Document, at: usize, text: &str) -> Vec<SyntaxEdit> {
        let mut selection = Selection::caret(at);
        doc.execute(&mut selection, EditCommand::Insert(text.into()))
            .unwrap()
            .iter()
            .map(SyntaxEdit::from)
            .collect()
    }

    fn class_at(h: &Highlights, byte: usize) -> Option<HighlightClass> {
        h.spans
            .iter()
            .find(|s| s.bytes.contains(&byte))
            .map(|s| s.class)
    }

    #[test]
    fn incremental_edits_match_a_fresh_parse() {
        let service = new_service();
        let mut doc = Document::from_text("fn a() {}\n");
        service.open(1, GrammarId::Rust, 0, doc.rope().clone(), 0..1000);
        latest(&service, 1);
        let mut from = doc.revision().0;
        for text in ["// c\n", "let x = 1;\n", "fn b() {}\n"] {
            let edits = type_at(&mut doc, 0, text);
            service.update(1, from, doc.revision().0, edits, doc.rope().clone());
            from = doc.revision().0;
        }
        let incremental = latest(&service, 1);
        assert_eq!(incremental.revision, doc.revision().0);

        let fresh = new_service();
        fresh.open(2, GrammarId::Rust, 0, doc.rope().clone(), 0..1000);
        assert_eq!(latest(&fresh, 2).spans, incremental.spans);
        // Inserted last at the start: "fn b() {}\n" then "let x = 1;\n" then the comment.
        assert_eq!(class_at(&incremental, 0), Some(HighlightClass::Keyword));
        assert_eq!(class_at(&incremental, 21), Some(HighlightClass::Comment));
    }

    #[test]
    fn enclosing_nodes_are_answered_for_the_asked_revision_only() {
        let service = new_service();
        let text = "fn a() { let x = (1 + 2); }\n";
        let doc = Document::from_text(text);
        service.open(1, GrammarId::Rust, 0, doc.rope().clone(), 0..1000);
        latest(&service, 1);
        let one = text.find('1').unwrap();
        service.request_enclosing(
            1,
            0,
            vec![Range {
                start: one,
                end: one + 1,
            }],
        );
        assert!(service.wait_idle(Duration::from_secs(10)));
        let answers = service.take_enclosing();
        let (_, answer) = &answers[0];
        assert_eq!(answer.revision, 0);
        let texts: Vec<&str> = answer.chains[0].iter().map(|r| &text[r.clone()]).collect();
        assert!(texts.contains(&"1 + 2"), "{texts:?}");
        assert!(texts.contains(&"(1 + 2)"), "{texts:?}");
        assert!(texts.contains(&"{ let x = (1 + 2); }"), "{texts:?}");
        // Innermost first, each larger than the one before.
        assert!(answer.chains[0].windows(2).all(|w| w[0].len() < w[1].len()));
        assert!(answer.chains[0].len() <= MAX_ENCLOSING);
        // A question about an older revision gets no answer.
        service.request_enclosing(1, 7, vec![Range { start: 0, end: 1 }]);
        assert!(service.wait_idle(Duration::from_secs(10)));
        assert!(service.take_enclosing().is_empty());
    }

    #[test]
    fn trees_of_documents_left_alone_are_dropped_and_made_again() {
        let limits = SyntaxLimits {
            max_tree_source: 1_000,
            min_trees: 2,
            ..SyntaxLimits::default()
        };
        let service = SyntaxService::new(limits, Arc::new(|| {}));
        let text = |i: u64| format!("// {i}\nfn a() {{ let x = (1 + 2); }}\n").repeat(8);
        let mut docs: Vec<Document> = (0..10).map(|i| Document::from_text(&text(i))).collect();
        let mut first = Vec::new();
        for (i, doc) in (0..).zip(&docs) {
            service.open(i, GrammarId::Rust, 0, doc.rope().clone(), 0..1000);
            first.push(latest(&service, i).spans);
            let counts = service.tree_counts();
            assert!(counts.source <= 1_000 || counts.held <= 2, "{counts:?}");
        }
        let counts = service.tree_counts();
        assert!(counts.held >= 2 && counts.dropped >= 6, "{counts:?}");

        // An edit continues a tree that is no longer there.
        let from = docs[0].revision().0;
        let edits = type_at(&mut docs[0], 0, "/* ");
        let to = docs[0].revision().0;
        service.update(0, from, to, edits, docs[0].rope().clone());
        let after = latest(&service, 0);
        let fresh = new_service();
        fresh.open(0, GrammarId::Rust, to, docs[0].rope().clone(), 0..1000);
        assert_eq!(after.revision, to);
        assert_eq!(after.spans, latest(&fresh, 0).spans);

        // A window and a question parse again too, with the same answer.
        service.request_window(1, 0..900);
        assert!(!latest(&service, 1).spans.is_empty());
        service.request_window(1, 0..1000);
        assert_eq!(latest(&service, 1).spans, first[1]);
        service.request_folds(2, 0);
        assert!(service.wait_idle(Duration::from_secs(10)));
        assert_eq!(service.take_folds().len(), 1);

        // Going back and forth between two drops nothing more.
        for i in [3, 4] {
            service.request_window(i, 0..900);
            latest(&service, i);
        }
        let dropped = service.tree_counts().dropped;
        for end in [800, 700, 600] {
            for i in [3, 4] {
                service.request_window(i, 0..end);
                latest(&service, i);
            }
        }
        assert_eq!(service.tree_counts().dropped, dropped);
        for i in 0..10 {
            service.close(i);
        }
        assert!(service.wait_idle(Duration::from_secs(10)));
        assert_eq!(service.tree_counts().held, 0);
    }

    const LANGUAGES: [(GrammarId, &str); 4] = [
        (
            GrammarId::Rust,
            "/// é\npub fn f(a: u32) -> u32 {\n    let s = \"x\";\n    a + 1\n}\n",
        ),
        (
            GrammarId::Python,
            "# é\nclass C:\n    def f(self, a):\n        return [a, \"x\"]\n",
        ),
        (
            GrammarId::TypeScript,
            "/* é */\nexport class C {\n  f(a: number) {\n    return `x${a}`;\n  }\n}\n",
        ),
        (
            GrammarId::Cpp,
            "// é\nnamespace n {\nint f(int a) {\n  return a + 1;\n}\n}\n",
        ),
    ];

    /// Open documents, and what a person does with them.
    struct Desk {
        service: SyntaxService,
        docs: Vec<(SyntaxDoc, GrammarId, Document)>,
        next: SyntaxDoc,
        random: u64,
    }

    impl Desk {
        fn new(limits: SyntaxLimits, documents: usize, bytes: usize, seed: u64) -> Self {
            let mut desk = Self {
                service: SyntaxService::new(limits, Arc::new(|| {})),
                docs: Vec::new(),
                next: 0,
                random: seed,
            };
            for n in 0..documents {
                let (grammar, text) = LANGUAGES[n % LANGUAGES.len()];
                let doc = Document::from_text(&text.repeat(bytes / text.len()));
                desk.docs.push((0, grammar, doc));
                desk.open(n);
            }
            desk
        }

        fn below(&mut self, n: usize) -> usize {
            self.random ^= self.random << 13;
            self.random ^= self.random >> 7;
            self.random ^= self.random << 17;
            (self.random % n.max(1) as u64) as usize
        }

        fn open(&mut self, n: usize) {
            let (id, grammar, doc) = &mut self.docs[n];
            *id = self.next;
            self.next += 1;
            let revision = doc.revision().0;
            self.service
                .open(*id, *grammar, revision, doc.rope().clone(), 0..4000);
        }

        /// Type over a few characters, sometimes so that much of the file
        /// reads differently.
        fn edit(&mut self, n: usize) {
            let texts = [
                "", "x", " y", "é", "\n", "{", "}", "\"", "/*", "*/", "'''", "f(1);",
            ];
            let text = texts[self.below(texts.len())];
            let len = self.docs[n].2.rope().len_chars();
            let anchor = self.below(len);
            let head = (anchor + self.below(6)).min(len);
            let undo = self.below(5) < 3;
            let (id, _, doc) = &mut self.docs[n];
            let from = doc.revision().0;
            let mut selection = Selection::caret(anchor);
            selection.head = head;
            let undone = if undo { doc.undo() } else { None };
            let changes = undone.map_or_else(
                || {
                    let insert = EditCommand::Insert(text.into());
                    doc.execute(&mut selection, insert).unwrap()
                },
                |(changes, _)| changes,
            );
            let edits: Vec<_> = changes.iter().map(SyntaxEdit::from).collect();
            let to = doc.revision().0;
            self.service
                .update(*id, from, to, edits, doc.rope().clone());
        }

        fn wait(&self) {
            assert!(self.service.wait_idle(Duration::from_secs(10)));
        }

        /// Everything the service says about a document has to be what a
        /// parse from the start says. With a syntax error the two can
        /// differ, also when no tree was ever dropped: false then, and no
        /// tree is handed out.
        fn check(&mut self, n: usize) -> bool {
            self.wait();
            let start = self.below(self.docs[n].2.rope().len_bytes());
            let (id, grammar, doc) = &self.docs[n];
            let rope = doc.rope();
            let revision = doc.revision().0;
            let here = start..start;
            let window = start..(start + 4000).min(rope.len_bytes());
            self.service.take_updates();
            self.service.take_folds();
            self.service.request_window(*id, window.clone());
            self.service.request_folds(*id, revision);
            self.service
                .request_enclosing(*id, revision, vec![here.clone()]);
            let highlights = latest(&self.service, *id);
            let mut fresh = SyntaxTree::new(*grammar).unwrap();
            assert!(fresh.parse(rope));
            assert_eq!(highlights.revision, revision);
            assert_eq!(highlights.window, window);
            let tree = self.service.trees().of(*grammar, &rope.to_string());
            let alone = fresh.current().unwrap();
            if alone.root_node().has_error() {
                assert!(tree.is_none());
                return false;
            }
            assert_eq!(*highlights.spans, fresh.highlights(rope, window));
            let folds = self.service.take_folds();
            let of = |(d, a): &(SyntaxDoc, FoldsAnswer)| *d == *id && a.revision == revision;
            assert_eq!(
                folds.into_iter().find(of).map(|(_, a)| a.folds),
                Some(fresh.folds(rope))
            );
            let chains = self.service.take_enclosing();
            let chains = chains
                .into_iter()
                .find(|(d, _)| d == id)
                .map(|(_, a)| a.chains);
            let expected = fresh.enclosing_ranges(here, MAX_ENCLOSING);
            assert_eq!(chains, Some(vec![expected]));
            let nodes = |tree: Tree| tree.root_node().to_sexp();
            assert_eq!(tree.map(nodes), Some(nodes(alone)));
            true
        }
    }

    /// Trees go and are made again all the time here, also between an edit
    /// and the next one, and while the worker is behind.
    fn work_at_random(rounds: usize, seed: u64) -> (TreeCounts, u64) {
        let limits = SyntaxLimits {
            max_tree_source: 30_000,
            min_trees: 2,
            ..SyntaxLimits::default()
        };
        let mut desk = Desk::new(limits, 7, 9_000, seed);
        let mut checked = 0;
        for _ in 0..rounds {
            let n = desk.below(desk.docs.len());
            match desk.below(8) {
                0 => {
                    desk.service.close(desk.docs[n].0);
                    desk.open(n);
                }
                1 | 2 => checked += u64::from(desk.check(n)),
                // Look at another place and leave again.
                3 => {
                    let at = desk.below(9_000);
                    let id = desk.docs[n].0;
                    desk.service.request_window(id, at..at + 2_000);
                }
                _ => (0..=desk.below(3)).for_each(|_| desk.edit(n)),
            }
            if desk.below(3) == 0 {
                desk.wait();
                let counts = desk.service.tree_counts();
                assert!(
                    counts.source <= limits.max_tree_source || counts.held <= limits.min_trees,
                    "{counts:?}"
                );
            }
        }
        for n in 0..desk.docs.len() {
            desk.check(n);
        }
        (desk.service.tree_counts(), checked)
    }

    #[test]
    fn documents_that_lose_their_trees_answer_like_a_fresh_parse() {
        let (counts, checked) = work_at_random(400, 0x2545_f491_4f6c_dd1d);
        assert!(counts.dropped > 50 && checked > 20, "{counts:?} {checked}");
    }

    #[test]
    #[ignore = "twenty seeds of the test above"]
    fn documents_that_lose_their_trees_answer_like_a_fresh_parse_for_longer() {
        for seed in 1..=20 {
            let (counts, checked) = work_at_random(2_000, seed * 0x9e37_79b9);
            println!("seed {seed}: {counts:?}, {checked} checked");
        }
    }

    /// Resident memory of this process in MiB.
    #[cfg(target_os = "linux")]
    fn resident() -> usize {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let line = status.lines().find(|l| l.starts_with("VmRSS")).unwrap();
        line.split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<usize>()
            .unwrap()
            / 1024
    }

    /// One key in each of several files of 900 KB in turns: the time until
    /// its colours, and the memory after each fifth of the rounds.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "measurement; run in release"]
    fn measure_large_documents_in_turns() {
        let unlimited = SyntaxLimits {
            min_trees: 100,
            ..SyntaxLimits::default()
        };
        let only: Option<usize> = std::env::var("CASE").ok().map(|c| c.parse().unwrap());
        let cases = [
            ("4 files", SyntaxLimits::default(), 4),
            ("8 files", SyntaxLimits::default(), 8),
            ("8 files, no tree dropped", unlimited, 8),
        ];
        for (n, (what, limits, documents)) in cases.into_iter().enumerate() {
            if only.is_some_and(|only| only != n) {
                continue;
            }
            let before = resident();
            let mut desk = Desk::new(limits, documents, 900 * 1024, 7);
            assert!(desk.service.wait_idle(Duration::from_secs(60)));
            let mut times = Vec::new();
            let mut memory = vec![resident() - before];
            for round in 0..100 {
                for n in 0..documents {
                    let (id, _, doc) = &mut desk.docs[n];
                    let from = doc.revision().0;
                    let edits = type_at(doc, 5 + round, "x");
                    let to = doc.revision().0;
                    let start = std::time::Instant::now();
                    desk.service
                        .update(*id, from, to, edits, doc.rope().clone());
                    desk.wait();
                    times.push(start.elapsed());
                }
                if round % 20 == 19 {
                    memory.push(resident() - before);
                }
            }
            times.sort();
            println!(
                "{what}: median {:.1?}, p95 {:.1?}, most {:.1?}; {memory:?} MiB; {:?}",
                times[times.len() / 2],
                times[times.len() * 95 / 100],
                times[times.len() - 1],
                desk.service.tree_counts()
            );
        }
    }

    #[test]
    fn a_skipped_revision_forces_a_full_parse() {
        let service = new_service();
        let mut doc = Document::from_text("fn a() {}\n");
        service.open(1, GrammarId::Rust, 0, doc.rope().clone(), 0..1000);
        latest(&service, 1);
        let _lost = type_at(&mut doc, 0, "// lost\n");
        let from = doc.revision().0;
        let edits = type_at(&mut doc, 0, "x");
        // Out of order: claims to continue from a revision the worker never saw.
        service.update(1, from, doc.revision().0, edits, doc.rope().clone());
        let result = latest(&service, 1);
        assert_eq!(result.revision, doc.revision().0);
        assert_eq!(
            class_at(&result, 2),
            Some(HighlightClass::Comment),
            "{result:?}"
        );
    }

    #[test]
    fn windows_and_span_counts_are_bounded() {
        let limits = SyntaxLimits {
            max_window_bytes: 100,
            max_spans: 5,
            ..SyntaxLimits::default()
        };
        let service = SyntaxService::new(limits, Arc::new(|| {}));
        let text = "fn a() { let x = 1; }\n".repeat(50);
        service.open(1, GrammarId::Rust, 0, Rope::from_str(&text), 0..usize::MAX);
        let result = latest(&service, 1);
        assert_eq!(result.window, 0..100);
        assert_eq!(result.spans.len(), 5);
        assert!(result.truncated);
    }

    #[test]
    fn closed_documents_publish_nothing_and_large_ones_have_no_tree() {
        let service = new_service();
        service.open(1, GrammarId::Rust, 0, Rope::from_str("fn a() {}"), 0..10);
        service.close(1);
        assert!(service.wait_idle(Duration::from_secs(10)));
        assert!(service.take_updates().is_empty());

        let big = "x".repeat(MAX_SYNTAX_BYTES + 1);
        service.open(2, GrammarId::Rust, 0, Rope::from_str(&big), 0..10);
        assert!(service.wait_idle(Duration::from_secs(10)));
        match service.take_updates().pop().unwrap().1 {
            SyntaxUpdate::Highlights {
                has_tree,
                highlights,
                ..
            } => {
                assert!(!has_tree);
                assert!(highlights.spans.is_empty());
            }
            SyntaxUpdate::Failed(err) => panic!("{err}"),
        }
    }
}
