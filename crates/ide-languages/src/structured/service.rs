//! Background analysis of structured documents. One worker thread; the
//! owner posts the latest text snapshot of a document (a cheap rope clone)
//! and never waits. Only the newest snapshot per document is kept, so
//! fast typing coalesces into one parse, and each result carries the
//! revision it describes so the owner can reject stale ones.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use ide_text::Rope;

use super::markdown::{LinkBase, lint};
use super::schema::{SchemaLimits, SchemaProblem, SchemaSet, validate};
use super::{Analysis, Format, Limits, MAX_ANALYSIS_BYTES, Severity, analyze};

/// One finished analysis.
#[derive(Debug, Clone)]
pub struct Analysed {
    pub doc: u64,
    pub revision: u64,
    pub format: Format,
    pub analysis: Arc<Analysis>,
    /// Schema problems (empty without a schema, or when the text has
    /// syntax errors: a partial tree would give false schema problems).
    pub schema_problems: Vec<SchemaProblem>,
}

struct Job {
    format: Format,
    revision: u64,
    rope: Rope,
    schema: Option<Arc<SchemaSet>>,
    links: Option<LinkBase>,
}

#[derive(Default)]
struct State {
    pending: HashMap<u64, Job>,
    results: Vec<Analysed>,
    busy: bool,
    stop: bool,
}

struct Shared {
    state: Mutex<State>,
    work: Condvar,
    idle: Condvar,
    limits: Limits,
    waker: Arc<dyn Fn() + Send + Sync>,
}

pub struct StructuredService {
    shared: Arc<Shared>,
    worker: Option<thread::JoinHandle<()>>,
}

impl std::fmt::Debug for StructuredService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StructuredService").finish_non_exhaustive()
    }
}

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared.state.lock().unwrap_or_else(|e| e.into_inner())
}

impl StructuredService {
    pub fn new(limits: Limits, waker: Arc<dyn Fn() + Send + Sync>) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            work: Condvar::new(),
            idle: Condvar::new(),
            limits,
            waker,
        });
        let worker = thread::Builder::new()
            .name("structured".into())
            // Schema validation recurses through data and references
            // (bounded): give it room.
            .stack_size(super::schema::STACK)
            .spawn({
                let shared = Arc::clone(&shared);
                move || worker_loop(&shared)
            })
            .map_err(|err| log::error!("could not start the structured-file worker: {err}"))
            .ok();
        Self { shared, worker }
    }

    /// Analyse `snapshot` (revision `revision` of `doc`). Texts over
    /// [`MAX_ANALYSIS_BYTES`] are refused (returns `false`). `links` lets
    /// Markdown lint check local link targets (on the worker).
    pub fn post(
        &self,
        doc: u64,
        format: Format,
        revision: u64,
        snapshot: Rope,
        schema: Option<Arc<SchemaSet>>,
        links: Option<LinkBase>,
    ) -> bool {
        if snapshot.len_bytes() > MAX_ANALYSIS_BYTES || self.worker.is_none() {
            return false;
        }
        lock(&self.shared).pending.insert(
            doc,
            Job {
                format,
                revision,
                rope: snapshot,
                schema,
                links,
            },
        );
        self.shared.work.notify_one();
        true
    }

    /// Forget a document (closed, or no longer structured).
    pub fn close(&self, doc: u64) {
        let mut state = lock(&self.shared);
        state.pending.remove(&doc);
        state.results.retain(|r| r.doc != doc);
    }

    pub fn take_results(&self) -> Vec<Analysed> {
        std::mem::take(&mut lock(&self.shared).results)
    }

    /// Block until the worker is idle (tests and headless tools).
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = lock(&self.shared);
        while state.busy || !state.pending.is_empty() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || self.worker.is_none() {
                return false;
            }
            state = self
                .shared
                .idle
                .wait_timeout(state, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }
}

impl Drop for StructuredService {
    fn drop(&mut self) {
        lock(&self.shared).stop = true;
        self.shared.work.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn worker_loop(shared: &Shared) {
    loop {
        let (
            doc,
            Job {
                format,
                revision,
                rope,
                schema,
                links,
            },
        ) = {
            let mut state = lock(shared);
            loop {
                if state.stop {
                    return;
                }
                let next = state.pending.keys().next().copied();
                if let Some(doc) = next {
                    let job = state.pending.remove(&doc).expect("listed");
                    state.busy = true;
                    break (doc, job);
                }
                shared.idle.notify_all();
                state = shared.work.wait(state).unwrap_or_else(|e| e.into_inner());
            }
        };
        let text = rope.to_string();
        let mut analysis = analyze(format, &text, shared.limits);
        if let Some(md) = &analysis.markdown {
            let found = lint(md, links.as_ref());
            analysis.problems.extend(found);
            analysis.problems.truncate(shared.limits.max_problems);
        }
        let analysis = Arc::new(analysis);
        let schema_problems = match &schema {
            Some(set)
                if !analysis
                    .problems
                    .iter()
                    .any(|p| p.severity == Severity::Error) =>
            {
                validate(&analysis, set, SchemaLimits::default())
            }
            _ => Vec::new(),
        };
        let mut state = lock(shared);
        state.busy = false;
        // A newer snapshot of the same document makes this one useless.
        if !state.pending.contains_key(&doc) {
            state.results.retain(|r| r.doc != doc);
            state.results.push(Analysed {
                doc,
                revision,
                format,
                analysis,
                schema_problems,
            });
            drop(state);
            (shared.waker)();
        } else {
            drop(state);
        }
        shared.idle.notify_all();
    }
}
