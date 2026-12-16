//! In-process language analysis (ADR 0095 and its amendments).
//!
//! Bundled extensions with the [`ProviderRole::Analysis`] role contribute
//! an [`Analyser`]: pure code that turns a text snapshot into diagnostics,
//! outline, folding, completion and formatting. This subsystem owns the
//! work:
//!
//! - **One worker per active analyser**, created on first use and stopped
//!   when no open document needs it. A stalled analyser can occupy at most
//!   its own thread, and the set of analysers is fixed at compile time.
//! - **One job at a time per analyser**, and only the newest waiting job per
//!   document and call, so fast typing coalesces.
//! - **Deadlines discard, they do not stop.** A job past its deadline is
//!   cancelled through its token and its result is dropped when it comes;
//!   the computation itself ends only when the analyser returns. Until
//!   then the analyser is *unhealthy* and gets no new job.
//! - **Failures count.** An overrun or a panic is a failure; after
//!   [`MAX_FAILURES`] in a session the analyser is switched off with a
//!   notice. Catching a panic is not a sandbox: an abort, a stack overflow
//!   or memory exhaustion still affect the whole process.
//! - **Every result is stamped** with the document revision, the settings
//!   it was computed with and the analyser's activation generation, and is
//!   used only while all three are current.
//! - **Retained state is host-owned**: a byte buffer per document, capped
//!   at what the analyser declared (and the host limit), dropped with the
//!   document or the analyser.
//!
//! Which provider serves each capability (precedence, merging, removal of
//! stale results) is decided by the composition root, which owns the
//! documents and the language servers; see `impl Ide` below.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ide_languages::LanguageId;
use ide_languages::analysis::{
    Analyser, AnalyserInfo, AnalysisBudget, AnalysisError, AnalysisLimits, AnalysisRequest,
    AnalysisResult, CompletionItem, FormatOptions, TextEdit,
};
use ide_languages::provider::{CancelToken, ProviderId};

use crate::documents::DocumentId;
use crate::subsystem::{Cx, Subsystem};

/// How long a call may run before its result is discarded.
pub const DEADLINE: Duration = Duration::from_secs(2);

/// Failures (overruns or panics) in one session before an analyser is
/// switched off.
pub const MAX_FAILURES: u8 = 3;

/// What a result was computed from. Used only while all three are current.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub revision: u64,
    /// A hash of the settings the analyser was given.
    pub settings: u64,
    /// The analyser's activation generation.
    pub activation: u64,
}

/// One call to make.
#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    Analyse,
    Complete {
        offset: usize,
    },
    Format {
        range: Option<Range<usize>>,
        options: FormatOptions,
    },
}

impl Call {
    fn kind(&self) -> CallKind {
        match self {
            Call::Analyse => CallKind::Analyse,
            Call::Complete { .. } => CallKind::Complete,
            Call::Format { .. } => CallKind::Format,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CallKind {
    Analyse,
    Complete,
    Format,
}

/// A job as the root posts it.
#[derive(Debug, Clone)]
pub struct Job {
    pub doc: DocumentId,
    pub revision: u64,
    pub language: LanguageId,
    pub text: Arc<str>,
    pub settings: Vec<(String, String)>,
    pub call: Call,
}

/// A finished completion or formatting call, for the root to use if the
/// document has not moved on.
#[derive(Debug, Clone)]
pub enum Answer {
    Completions {
        doc: DocumentId,
        stamp: Stamp,
        offset: usize,
        items: Vec<CompletionItem>,
    },
    Edits {
        doc: DocumentId,
        stamp: Stamp,
        edits: Result<Vec<TextEdit>, String>,
    },
}

enum Output {
    Analysis(AnalysisResult),
    Completions(Vec<CompletionItem>),
    Edits(Vec<TextEdit>),
}

enum Failure {
    Error(AnalysisError),
    Panic,
}

struct Work {
    job: Job,
    stamp: Stamp,
    state: Option<Vec<u8>>,
    cancel: CancelToken,
    deadline: Instant,
}

struct Done {
    doc: DocumentId,
    stamp: Stamp,
    call: Call,
    text: Arc<str>,
    outcome: Result<Output, Failure>,
}

struct Running {
    cancel: CancelToken,
    deadline: Instant,
    overran: bool,
}

/// One active analyser and its worker.
struct Slot {
    analyser: Arc<dyn Analyser>,
    info: AnalyserInfo,
    activation: u64,
    jobs: Option<Sender<Work>>,
    done: Receiver<Done>,
    thread: Option<JoinHandle<()>>,
    running: Option<Running>,
    waiting: BTreeMap<(DocumentId, CallKind), Job>,
    failures: u8,
    off: bool,
}

impl std::fmt::Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Slot")
            .field("analyser", &self.analyser)
            .field("activation", &self.activation)
            .field("running", &self.running.is_some())
            .field("waiting", &self.waiting.len())
            .field("failures", &self.failures)
            .field("off", &self.off)
            .finish()
    }
}

impl Slot {
    fn start(
        analyser: Arc<dyn Analyser>,
        activation: u64,
        limits: AnalysisLimits,
        waker: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        let info = analyser.info();
        let (jobs, inbox) = mpsc::channel::<Work>();
        let (outbox, done) = mpsc::channel::<Done>();
        let worker = Arc::clone(&analyser);
        let thread = std::thread::Builder::new()
            .name(format!("analysis {}", info.source))
            .spawn(move || {
                for work in inbox {
                    let finished = run(&*worker, work, &limits);
                    if outbox.send(finished).is_err() {
                        break;
                    }
                    waker();
                }
            })?;
        Ok(Slot {
            analyser,
            info,
            activation,
            jobs: Some(jobs),
            done,
            thread: Some(thread),
            running: None,
            waiting: BTreeMap::new(),
            failures: 0,
            off: false,
        })
    }

    /// Stop taking work. The worker thread ends when its current call (if
    /// any) returns; it is not joined, because a stalled call would block.
    fn stop(&mut self) {
        if let Some(running) = &self.running {
            running.cancel.cancel();
        }
        self.jobs = None;
        self.waiting.clear();
        if let Some(thread) = self.thread.take()
            && self.running.is_none()
        {
            let _ = thread.join();
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Run one call on the worker, catching a panic.
fn run(analyser: &dyn Analyser, work: Work, limits: &AnalysisLimits) -> Done {
    let budget = AnalysisBudget::new(work.cancel.clone(), work.deadline);
    let job = &work.job;
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let request = AnalysisRequest {
            language: &job.language,
            revision: job.revision,
            text: &job.text,
            settings: &job.settings,
            state: work.state.as_deref(),
            budget: &budget,
            limits,
        };
        match &job.call {
            Call::Analyse => analyser.analyse(&request).map(Output::Analysis),
            Call::Complete { offset } => analyser
                .complete(&request, *offset)
                .map(Output::Completions),
            Call::Format { range, options } => analyser
                .format(&request, range.clone(), *options)
                .map(Output::Edits),
        }
    }));
    Done {
        doc: job.doc,
        stamp: work.stamp,
        call: job.call.clone(),
        text: Arc::clone(&job.text),
        outcome: match outcome {
            Ok(Ok(output)) => Ok(output),
            Ok(Err(error)) => Err(Failure::Error(error)),
            Err(_) => Err(Failure::Panic),
        },
    }
}

/// Per-document state.
#[derive(Debug)]
pub struct DocState {
    pub provider: ProviderId,
    /// The source label of its diagnostics.
    pub source: String,
    /// The newest accepted analysis.
    pub result: Option<(Stamp, Arc<AnalysisResult>)>,
    /// Retained state from the last analysis (bounded).
    state: Option<Vec<u8>>,
    /// What was last posted for analysis.
    pub posted: Option<(u64, u64)>,
    /// The analysis is newer than what was published.
    pub fresh: bool,
    /// What the root last published from this analyser.
    pub published: Serving,
}

/// Which capabilities the analyser serves for a document, as the root
/// decided (precedence, ADR 0095 amendment 7).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Serving {
    pub diagnostics: bool,
    pub outline: bool,
    pub folds: bool,
}

/// The analysis subsystem.
pub(crate) struct AnalysisState {
    limits: AnalysisLimits,
    deadline: Duration,
    slots: BTreeMap<ProviderId, Slot>,
    next_activation: u64,
    pub(crate) docs: HashMap<DocumentId, DocState>,
    answers: Vec<Answer>,
    notices: Vec<String>,
}

impl std::fmt::Debug for AnalysisState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnalysisState")
            .field("slots", &self.slots)
            .field("docs", &self.docs.len())
            .finish_non_exhaustive()
    }
}

/// A hash of an analyser's settings (FNV-1a), the "settings generation" of
/// a stamp.
pub fn settings_hash(settings: &[(String, String)]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for (key, value) in settings {
        for byte in key.bytes().chain([0]).chain(value.bytes()).chain([0]) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

impl AnalysisState {
    pub(crate) fn new() -> Self {
        Self {
            limits: AnalysisLimits::DEFAULT,
            deadline: DEADLINE,
            slots: BTreeMap::new(),
            next_activation: 0,
            docs: HashMap::new(),
            answers: Vec::new(),
            notices: Vec::new(),
        }
    }

    /// Tests: a shorter deadline.
    #[cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]
    pub(crate) fn set_deadline(&mut self, deadline: Duration) {
        self.deadline = deadline;
    }

    /// Activate `provider` if it is not active yet. `false` when its
    /// worker could not start or it was switched off this session.
    pub(crate) fn activate(
        &mut self,
        provider: &ProviderId,
        analyser: impl FnOnce() -> Option<Arc<dyn Analyser>>,
        waker: &Arc<dyn Fn() + Send + Sync>,
    ) -> bool {
        if let Some(slot) = self.slots.get(provider) {
            return !slot.off;
        }
        let Some(analyser) = analyser() else {
            return false;
        };
        self.next_activation += 1;
        match Slot::start(
            analyser,
            self.next_activation,
            self.limits,
            Arc::clone(waker),
        ) {
            Ok(slot) => {
                self.slots.insert(provider.clone(), slot);
                true
            }
            Err(err) => {
                self.notices
                    .push(format!("The {provider} analyser could not start: {err}"));
                false
            }
        }
    }

    /// The source label of an active analyser's diagnostics.
    pub(crate) fn source(&self, provider: &ProviderId) -> Option<String> {
        self.slots.get(provider).map(|s| s.info.source.clone())
    }

    /// The analyser's declared extras (completion, formatting).
    pub(crate) fn info(&self, provider: &ProviderId) -> Option<&AnalyserInfo> {
        self.slots.get(provider).map(|s| &s.info)
    }

    /// The analyser was switched off this session.
    pub(crate) fn is_off(&self, provider: &ProviderId) -> bool {
        self.slots.get(provider).is_some_and(|s| s.off)
    }

    /// Start tracking `doc` for `provider` (already active).
    pub(crate) fn attach(&mut self, doc: DocumentId, provider: &ProviderId) {
        let source = self.source(provider).unwrap_or_default();
        self.docs.insert(
            doc,
            DocState {
                provider: provider.clone(),
                source,
                result: None,
                state: None,
                posted: None,
                fresh: false,
                published: Serving::default(),
            },
        );
    }

    /// Stop tracking `doc`: its waiting jobs, results and state go.
    pub(crate) fn detach(&mut self, doc: DocumentId) -> Option<DocState> {
        let state = self.docs.remove(&doc)?;
        if let Some(slot) = self.slots.get_mut(&state.provider) {
            slot.waiting.retain(|(d, _), _| *d != doc);
        }
        Some(state)
    }

    /// Stop analysers no tracked document uses (deactivation: their
    /// workers end, their activation generation is retired).
    pub(crate) fn stop_unused(&mut self) {
        let used: Vec<ProviderId> = self.docs.values().map(|d| d.provider.clone()).collect();
        // Switched-off analysers stay listed so they are not started
        // again this session.
        self.slots.retain(|id, slot| slot.off || used.contains(id));
    }

    /// Forget a provider entirely (its extension was disabled): a later
    /// enable starts it with a new activation generation and no failures.
    pub(crate) fn forget(&mut self, provider: &ProviderId) {
        self.slots.remove(provider);
    }

    /// The providers with a slot (active or switched off).
    pub(crate) fn providers(&self) -> Vec<ProviderId> {
        self.slots.keys().cloned().collect()
    }

    /// The stamp a job for `doc` would carry now.
    pub(crate) fn stamp(
        &self,
        provider: &ProviderId,
        revision: u64,
        settings: u64,
    ) -> Option<Stamp> {
        let slot = self.slots.get(provider)?;
        Some(Stamp {
            revision,
            settings,
            activation: slot.activation,
        })
    }

    /// Queue a call. The newest job per document and call replaces an
    /// older waiting one. Refused when the analyser is off, or the text
    /// is over the input limit.
    pub(crate) fn post(&mut self, provider: &ProviderId, job: Job) -> Result<(), String> {
        if job.text.len() > self.limits.max_input_bytes {
            return Err(format!(
                "the file is larger than {} MiB, so it is not analysed",
                self.limits.max_input_bytes / (1024 * 1024)
            ));
        }
        let slot = self
            .slots
            .get_mut(provider)
            .ok_or_else(|| format!("{provider} is not active"))?;
        if slot.off {
            return Err(format!("{provider} is switched off for this session"));
        }
        if job.call == Call::Analyse
            && let Some(doc) = self.docs.get_mut(&job.doc)
        {
            doc.posted = Some((job.revision, settings_hash(&job.settings)));
        }
        slot.waiting.insert((job.doc, job.call.kind()), job);
        Ok(())
    }

    /// Hand each idle analyser its next job.
    fn schedule(&mut self, now: Instant) {
        for (provider, slot) in self.slots.iter_mut() {
            if slot.running.is_some() || slot.off {
                continue;
            }
            let Some(jobs) = &slot.jobs else {
                continue;
            };
            // Analysis first: completion and formatting are answered only
            // for the text they were asked at anyway.
            let Some(key) = slot.waiting.keys().next().copied() else {
                continue;
            };
            let job = slot.waiting.remove(&key).expect("present");
            let stamp = Stamp {
                revision: job.revision,
                settings: settings_hash(&job.settings),
                activation: slot.activation,
            };
            let state = self
                .docs
                .get(&job.doc)
                .filter(|d| d.provider == *provider)
                .and_then(|d| d.state.clone());
            let cancel = CancelToken::new();
            let deadline = now + self.deadline;
            if jobs
                .send(Work {
                    job,
                    stamp,
                    state,
                    cancel: cancel.clone(),
                    deadline,
                })
                .is_ok()
            {
                slot.running = Some(Running {
                    cancel,
                    deadline,
                    overran: false,
                });
            }
        }
    }

    /// Take finished calls, count failures, notice overruns.
    fn collect(&mut self, now: Instant) {
        let limits = self.limits;
        for (provider, slot) in &mut self.slots {
            while let Ok(done) = slot.done.try_recv() {
                let overran = slot.running.take().is_some_and(|r| r.overran);
                let current = !overran && done.stamp.activation == slot.activation;
                match done.outcome {
                    Err(Failure::Panic) => {
                        log::warn!("analyser {provider} panicked; its result is dropped");
                        if !overran {
                            fail(provider, slot, &mut self.notices, "it failed");
                        }
                    }
                    Err(Failure::Error(AnalysisError::Failed(why))) => {
                        log::warn!("analyser {provider} failed: {why}");
                    }
                    Err(Failure::Error(_)) => {}
                    Ok(_) if !current => {}
                    Ok(Output::Analysis(mut result)) => {
                        let Some(doc) = self.docs.get_mut(&done.doc) else {
                            continue;
                        };
                        if doc.provider != *provider {
                            continue;
                        }
                        let cap = slot.info.state_bytes;
                        let dropped = result.bound(&done.text, &limits, cap);
                        if dropped > 0 {
                            log::warn!(
                                "analyser {provider}: dropped {dropped} result(s) with invalid ranges"
                            );
                        }
                        doc.state = result.state.take();
                        doc.result = Some((done.stamp, Arc::new(result)));
                        doc.fresh = true;
                    }
                    Ok(Output::Completions(mut items)) => {
                        let Call::Complete { offset } = done.call else {
                            continue;
                        };
                        ide_languages::analysis::bound_completions(&mut items, &limits);
                        self.answers.push(Answer::Completions {
                            doc: done.doc,
                            stamp: done.stamp,
                            offset,
                            items,
                        });
                    }
                    Ok(Output::Edits(mut edits)) => {
                        let checked =
                            ide_languages::analysis::check_edits(&mut edits, &done.text, &limits)
                                .map(|()| edits);
                        self.answers.push(Answer::Edits {
                            doc: done.doc,
                            stamp: done.stamp,
                            edits: checked,
                        });
                    }
                }
            }
            // A call past its deadline: stop waiting, ask it to stop, and
            // give the analyser nothing new until it returns.
            if let Some(running) = &mut slot.running
                && !running.overran
                && now >= running.deadline
            {
                running.overran = true;
                running.cancel.cancel();
                fail(provider, slot, &mut self.notices, "it took too long");
            }
        }
    }

    /// Take finished completion and formatting answers.
    pub(crate) fn take_answers(&mut self) -> Vec<Answer> {
        std::mem::take(&mut self.answers)
    }

    /// Take notices for the user.
    pub(crate) fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// The analyser is running a call past its deadline.
    pub(crate) fn is_unhealthy(&self, provider: &ProviderId) -> bool {
        self.slots
            .get(provider)
            .and_then(|s| s.running.as_ref())
            .is_some_and(|r| r.overran)
    }

    /// Work waiting or running (tests).
    #[cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]
    pub(crate) fn busy(&self) -> bool {
        self.slots
            .values()
            .any(|s| !s.off && (s.running.is_some() || !s.waiting.is_empty()))
    }

    /// Live worker threads (tests: none while no document needs one).
    #[cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]
    pub(crate) fn workers(&self) -> usize {
        self.slots.values().filter(|s| s.thread.is_some()).count()
    }

    /// Bytes of retained state held for `doc`.
    pub(crate) fn retained_bytes(&self, doc: DocumentId) -> usize {
        self.docs
            .get(&doc)
            .and_then(|d| d.state.as_ref())
            .map_or(0, Vec::len)
    }

    /// Run one step outside the root's poll (tests and headless waits).
    pub(crate) fn step(&mut self, now: Instant) {
        self.collect(now);
        self.schedule(now);
    }
}

fn fail(provider: &ProviderId, slot: &mut Slot, notices: &mut Vec<String>, why: &str) {
    slot.failures = slot.failures.saturating_add(1);
    if slot.failures >= MAX_FAILURES && !slot.off {
        slot.off = true;
        slot.waiting.clear();
        notices.push(format!(
            "The {} analyser ({provider}) is switched off for this session: {why} {} times. \
             Disable and enable its extension, or restart, to try again.",
            slot.info.source, MAX_FAILURES
        ));
    }
}

impl Subsystem for AnalysisState {
    fn poll(&mut self, cx: &mut Cx<'_>) {
        self.step(cx.now);
    }

    fn shutdown(&mut self) {
        for slot in self.slots.values_mut() {
            slot.stop();
        }
        self.slots.clear();
        self.docs.clear();
    }
}

// ---- the composition root's part: bindings, precedence, publishing --------

use ide_languages::analysis::{DiagnosticSeverity, FoldKind};
use ide_languages::lsp::semantic::{Fold, SemanticOp};
use ide_languages::provider::ProviderRole;

use super::Ide;
use crate::config::AnalysisPreference;
use crate::documents::{DiagnosticsFreshness, DocumentDiagnostic, Severity};
use crate::semantics::{Folds, Outline, OutlineEntry};

/// What the analyser should serve for a document right now.
fn serving(
    preference: AnalysisPreference,
    server: bool,
    supports: impl Fn(SemanticOp) -> bool,
) -> Serving {
    match preference {
        AnalysisPreference::Server => Serving::default(),
        AnalysisPreference::Analyser => Serving {
            diagnostics: true,
            outline: true,
            folds: true,
        },
        AnalysisPreference::Auto | AnalysisPreference::Merge => Serving {
            diagnostics: preference == AnalysisPreference::Merge || !server,
            outline: !(server && supports(SemanticOp::DocumentSymbols)),
            folds: !(server && supports(SemanticOp::FoldingRanges)),
        },
    }
}

impl Ide {
    /// The analysis provider bound to a document's language, if any and if
    /// the user's preference lets it serve.
    fn analysis_binding(&self, id: DocumentId) -> Option<ProviderId> {
        let doc = self.documents.get(&id)?;
        if self.analysis_preference(&doc.language) == AnalysisPreference::Server {
            return None;
        }
        let provider = self
            .languages
            .get(&doc.language)?
            .providers
            .get(ProviderRole::Analysis)?;
        self.providers
            .get(provider)
            .filter(|p| p.roles().contains(&ProviderRole::Analysis))
            .filter(|p| p.origin() == ide_contracts::Origin::BuiltIn)?;
        Some(provider.clone())
    }

    fn analysis_preference(&self, language: &LanguageId) -> AnalysisPreference {
        self.settings
            .language
            .get(language.as_str())
            .and_then(|l| l.analysis)
            .unwrap_or_default()
    }

    /// The analyser's own settings for a document: every setting its
    /// extension declares, resolved for the document's language.
    fn analysis_settings(
        &self,
        provider: &ProviderId,
        language: &LanguageId,
    ) -> Vec<(String, String)> {
        let extension = provider.owner();
        let Some(record) = self.extensions.get(extension) else {
            return Vec::new();
        };
        let keys: Vec<String> = record
            .manifest
            .as_ref()
            .map(|m| {
                m.contributes
                    .settings
                    .iter()
                    .map(|s| s.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        keys.into_iter()
            .filter_map(|key| {
                let effective = self.extension_setting(extension, &key, Some(language.as_str()))?;
                let value = match effective.value {
                    ide_extensions::settings::SettingData::Bool(b) => b.to_string(),
                    ide_extensions::settings::SettingData::Integer(i) => i.to_string(),
                    ide_extensions::settings::SettingData::Text(t) => t,
                    ide_extensions::settings::SettingData::List(l) => l.join(","),
                };
                let short = key
                    .strip_prefix(&format!("{extension}."))
                    .unwrap_or(&key)
                    .to_owned();
                Some((short, value))
            })
            .collect()
    }

    /// What the analyser serves for `id` now.
    fn analysis_serving(&self, id: DocumentId) -> Serving {
        let Some(doc) = self.documents.get(&id) else {
            return Serving::default();
        };
        let preference = self.analysis_preference(&doc.language);
        let server = doc.service.clone();
        serving(preference, server.is_some(), |op| {
            server
                .as_ref()
                .is_some_and(|k| self.services.supports(k, op))
        })
    }

    /// Once per owner turn: bind documents to analysers, post edited
    /// texts, publish what arrived, and remove what no longer applies.
    pub(crate) fn analysis_tick(&mut self, now: Instant) {
        // Documents that closed, or whose binding changed (language,
        // extension disabled, preference), lose their analysis.
        let tracked: Vec<(DocumentId, ProviderId)> = self
            .analysis
            .docs
            .iter()
            .map(|(id, d)| (*id, d.provider.clone()))
            .collect();
        for (id, provider) in tracked {
            if self.analysis_binding(id).as_ref() != Some(&provider) {
                self.analysis_unpublish(id);
                self.analysis.detach(id);
            }
        }
        // Providers whose extension is gone are forgotten, so enabling it
        // again starts afresh.
        for provider in self.analysis.providers() {
            if self.providers.get(&provider).is_none()
                || !self
                    .languages
                    .iter()
                    .any(|l| l.providers.get(ProviderRole::Analysis) == Some(&provider))
            {
                self.analysis.forget(&provider);
            }
        }
        let ids: Vec<DocumentId> = self.documents.keys().copied().collect();
        for id in ids {
            if self.analysis.docs.contains_key(&id) {
                continue;
            }
            let Some(provider) = self.analysis_binding(id) else {
                continue;
            };
            let providers = &self.providers;
            let ready = self.analysis.activate(
                &provider,
                || providers.get(&provider).and_then(|p| p.analyser()),
                &self.waker,
            );
            if ready {
                self.analysis.attach(id, &provider);
            }
        }
        self.analysis.stop_unused();
        // Post texts that changed since their last analysis.
        let tracked: Vec<(DocumentId, ProviderId)> = self
            .analysis
            .docs
            .iter()
            .map(|(id, d)| (*id, d.provider.clone()))
            .collect();
        for (id, provider) in tracked {
            let Some(doc) = self.documents.get(&id) else {
                continue;
            };
            let language = doc.language.clone();
            let revision = doc.revision().0;
            let settings = self.analysis_settings(&provider, &language);
            let posted = Some((revision, settings_hash(&settings)));
            if self.analysis.docs[&id].posted == posted {
                continue;
            }
            let text: Arc<str> = Arc::from(self.documents[&id].text.rope().to_string());
            let job = Job {
                doc: id,
                revision,
                language,
                text,
                settings,
                call: Call::Analyse,
            };
            if let Err(why) = self.analysis.post(&provider, job) {
                log::debug!("analysis of document {}: {why}", id.0);
                if let Some(d) = self.analysis.docs.get_mut(&id) {
                    d.posted = posted;
                }
            }
        }
        self.analysis.step(now);
        // Publish fresh results, and follow changes of who serves what.
        let ids: Vec<DocumentId> = self.analysis.docs.keys().copied().collect();
        for id in ids {
            let serving = self.analysis_serving(id);
            let state = &self.analysis.docs[&id];
            if state.fresh || state.published != serving {
                self.analysis_publish(id, serving);
            }
        }
        self.analysis_answers();
        for notice in self.analysis.take_notices() {
            self.notices.push(super::Notice::Warning(notice));
        }
    }

    /// The current analysis of `id`, if its stamp still holds.
    fn analysis_current(&self, id: DocumentId) -> Option<Arc<AnalysisResult>> {
        let state = self.analysis.docs.get(&id)?;
        let (stamp, result) = state.result.as_ref()?;
        let doc = self.documents.get(&id)?;
        let settings = settings_hash(&self.analysis_settings(&state.provider, &doc.language));
        let expected = self
            .analysis
            .stamp(&state.provider, doc.revision().0, settings)?;
        (*stamp == expected).then(|| Arc::clone(result))
    }

    /// The analyser's diagnostics for `id`, converted (empty when it does
    /// not serve diagnostics or has no current result).
    pub(crate) fn analysis_diagnostics(&self, id: DocumentId) -> Vec<DocumentDiagnostic> {
        if !self
            .analysis
            .docs
            .get(&id)
            .is_some_and(|d| d.published.diagnostics)
        {
            return Vec::new();
        }
        let Some(result) = self.analysis_current(id) else {
            return Vec::new();
        };
        let Some(doc) = self.documents.get(&id) else {
            return Vec::new();
        };
        let source = self.analysis.docs[&id].source.clone();
        let inspections = crate::inspections::Inspections::new(&self.settings.inspections);
        let relative = match self.owner_root(&doc.path) {
            Some(w) => doc
                .path
                .strip_prefix(w.root())
                .unwrap_or(&doc.path)
                .to_path_buf(),
            None => doc.path.clone(),
        };
        result
            .diagnostics
            .iter()
            .filter_map(|d| {
                let severity = match d.severity {
                    DiagnosticSeverity::Error => Severity::Error,
                    DiagnosticSeverity::Warning => Severity::Warning,
                    DiagnosticSeverity::Information => Severity::Information,
                    DiagnosticSeverity::Hint => Severity::Hint,
                };
                let severity =
                    inspections.severity(severity, Some(&source), d.code.as_deref(), &relative)?;
                Some(DocumentDiagnostic {
                    range: doc.text.byte_to_char(d.range.start)..doc.text.byte_to_char(d.range.end),
                    severity,
                    message: d.message.clone(),
                    source: Some(source.clone()),
                    code: d.code.clone(),
                })
            })
            .collect()
    }

    /// Put what the analyser serves in place, and take back what it no
    /// longer serves.
    fn analysis_publish(&mut self, id: DocumentId, serving: Serving) {
        let Some(state) = self.analysis.docs.get_mut(&id) else {
            return;
        };
        let before = state.published;
        state.published = serving;
        state.fresh = false;
        let source = state.source.clone();
        // Diagnostics: the analyser's entries are replaced, a server's
        // are kept.
        let mine = self.analysis_diagnostics(id);
        if let Some(doc) = self.documents.get_mut(&id) {
            let old = doc.diagnostics.clone();
            doc.diagnostics
                .retain(|d| d.source.as_deref() != Some(source.as_str()));
            doc.diagnostics.extend(mine);
            if doc.service.is_none() && serving.diagnostics {
                doc.diagnostics_freshness = DiagnosticsFreshness::Versioned {
                    version: doc.lsp_version(),
                    mapped: false,
                };
            }
            if doc.diagnostics != old {
                self.mark(crate::invalidations::Invalidation::Diagnostics { doc: None });
            }
        }
        // Outline and folds are pulled; a stored answer of the analyser
        // that it no longer serves is removed, so the next request goes to
        // the server.
        let mut touched = false;
        for outline in [true, false] {
            let (was, now) = if outline {
                (before.outline, serving.outline)
            } else {
                (before.folds, serving.folds)
            };
            if was && !now && self.semantic_holds(id, outline) {
                self.semantic_forget(id, outline);
                touched = true;
            }
            if now && self.semantic_holds(id, outline) {
                touched |= if outline {
                    self.analysis_fill_outline(id)
                } else {
                    self.analysis_fill_folds(id)
                };
            }
        }
        if touched {
            self.mark(crate::invalidations::Invalidation::Semantics {
                doc: crate::invalidations::document(id),
            });
        }
    }

    /// Remove everything the analyser published for `id`.
    fn analysis_unpublish(&mut self, id: DocumentId) {
        if self.analysis.docs.contains_key(&id) {
            self.analysis_publish(id, Serving::default());
            // `analysis_publish` re-adds current diagnostics only when
            // served; nothing is served now.
        }
    }

    /// Diagnostics a server just sent for `id`, with the analyser's kept
    /// alongside when they are merged (`merge`, or `analyser`).
    pub(crate) fn analysis_merge_into(
        &self,
        id: DocumentId,
        diagnostics: &mut Vec<DocumentDiagnostic>,
    ) {
        diagnostics.extend(self.analysis_diagnostics(id));
    }

    /// Serve an outline request from the analyser. `false` when it does
    /// not serve outlines for `id`.
    pub(crate) fn request_analysis_outline(&mut self, id: DocumentId) -> bool {
        if !self.analysis.docs.contains_key(&id) || !self.analysis_serving(id).outline {
            return false;
        }
        if !self.analysis_fill_outline(id) {
            // Not analysed yet: an empty outline for now, filled when the
            // analysis arrives (it replaces the stored one for this doc).
            let revision = self.documents[&id].revision();
            self.semantic_set_outline(Outline {
                doc: id,
                revision,
                entries: Vec::new(),
                truncated: false,
            });
        }
        true
    }

    pub(crate) fn request_analysis_folds(&mut self, id: DocumentId) -> bool {
        if !self.analysis.docs.contains_key(&id) || !self.analysis_serving(id).folds {
            return false;
        }
        if !self.analysis_fill_folds(id) {
            let revision = self.documents[&id].revision();
            self.semantic_set_folds(Folds {
                doc: id,
                revision,
                folds: Vec::new(),
            });
        }
        true
    }

    fn analysis_fill_outline(&mut self, id: DocumentId) -> bool {
        let Some(result) = self.analysis_current(id) else {
            return false;
        };
        let doc = &self.documents[&id];
        let text = &doc.text;
        let entries = result
            .outline
            .iter()
            .map(|o| OutlineEntry {
                name: o.name.clone(),
                detail: o.detail.clone(),
                kind: o.kind,
                range: text.byte_to_char(o.range.start)..text.byte_to_char(o.range.end),
                selection: text.byte_to_char(o.selection.start)..text.byte_to_char(o.selection.end),
                depth: o.depth as usize,
            })
            .collect();
        let revision = doc.revision();
        self.semantic_set_outline(Outline {
            doc: id,
            revision,
            entries,
            truncated: result.truncated,
        });
        true
    }

    fn analysis_fill_folds(&mut self, id: DocumentId) -> bool {
        let Some(result) = self.analysis_current(id) else {
            return false;
        };
        let doc = &self.documents[&id];
        let text = &doc.text;
        let mut folds: Vec<Fold> = result
            .folds
            .iter()
            .filter_map(|f| {
                let start = text.char_to_line(text.byte_to_char(f.range.start));
                let end_char = text.byte_to_char(f.range.end);
                let end = text.char_to_line(
                    end_char
                        .saturating_sub(1)
                        .max(text.byte_to_char(f.range.start)),
                );
                (end > start).then(|| Fold {
                    start_line: u32::try_from(start).unwrap_or(u32::MAX),
                    end_line: u32::try_from(end).unwrap_or(u32::MAX),
                    kind: f.kind.map(|k| match k {
                        FoldKind::Comment => "comment".to_owned(),
                        FoldKind::Region => "region".to_owned(),
                    }),
                })
            })
            .collect();
        folds.sort_by_key(|f| (f.start_line, std::cmp::Reverse(f.end_line)));
        folds.dedup_by_key(|f| f.start_line);
        let revision = doc.revision();
        self.semantic_set_folds(Folds {
            doc: id,
            revision,
            folds,
        });
        true
    }

    /// Whether the analyser serves `op` (completion, formatting) for `id`.
    fn analysis_serves_op(&self, id: DocumentId, op: SemanticOp) -> Option<ProviderId> {
        let state = self.analysis.docs.get(&id)?;
        let info = self.analysis.info(&state.provider)?;
        let offered = match op {
            SemanticOp::Completion => info.completion,
            SemanticOp::Formatting | SemanticOp::RangeFormatting => info.formatting,
            _ => false,
        };
        if !offered {
            return None;
        }
        let doc = self.documents.get(&id)?;
        let served = match self.analysis_preference(&doc.language) {
            AnalysisPreference::Server => false,
            AnalysisPreference::Analyser => true,
            AnalysisPreference::Auto | AnalysisPreference::Merge => !doc
                .service
                .as_ref()
                .is_some_and(|k| self.services.supports(k, op)),
        };
        served.then(|| state.provider.clone())
    }

    fn analysis_job(&self, id: DocumentId, provider: &ProviderId, call: Call) -> Option<Job> {
        let doc = self.documents.get(&id)?;
        Some(Job {
            doc: id,
            revision: doc.revision().0,
            language: doc.language.clone(),
            text: Arc::from(doc.text.rope().to_string()),
            settings: self.analysis_settings(provider, &doc.language),
            call,
        })
    }

    /// Ask the analyser for completion at the caret. `false` when it does
    /// not serve completion for `id`.
    pub(crate) fn request_analysis_completion(&mut self, id: DocumentId) -> bool {
        let Some(provider) = self.analysis_serves_op(id, SemanticOp::Completion) else {
            return false;
        };
        let doc = &self.documents[&id];
        let offset = doc.text.char_to_byte(doc.selection.head);
        let Some(job) = self.analysis_job(id, &provider, Call::Complete { offset }) else {
            return false;
        };
        if let Err(why) = self.analysis.post(&provider, job) {
            self.notices.push(super::Notice::Info(why));
        }
        self.analysis.step(Instant::now());
        true
    }

    /// Ask the analyser to format the document, or a char range of it.
    /// `None` when it does not serve formatting for `id`.
    pub(crate) fn request_analysis_format(
        &mut self,
        id: DocumentId,
        range: Option<Range<usize>>,
    ) -> Option<Result<(), String>> {
        let op = if range.is_some() {
            SemanticOp::RangeFormatting
        } else {
            SemanticOp::Formatting
        };
        let provider = self.analysis_serves_op(id, op)?;
        let f = match self.formatting_of(id) {
            Ok(f) => f,
            Err(e) => return Some(Err(e)),
        };
        let doc = &self.documents[&id];
        let range = range.map(|r| doc.text.char_to_byte(r.start)..doc.text.char_to_byte(r.end));
        let call = Call::Format {
            range,
            options: FormatOptions {
                tab_size: f.tab_size,
                insert_spaces: f.insert_spaces,
            },
        };
        let job = self.analysis_job(id, &provider, call)?;
        let posted = self.analysis.post(&provider, job);
        self.analysis.step(Instant::now());
        Some(posted)
    }

    /// Use finished completion and formatting answers whose document has
    /// not moved on.
    fn analysis_answers(&mut self) {
        for answer in self.analysis.take_answers() {
            match answer {
                Answer::Completions {
                    doc: id,
                    stamp,
                    offset,
                    items,
                } => {
                    let Some(doc) = self.documents.get(&id) else {
                        continue;
                    };
                    if doc.revision().0 != stamp.revision
                        || doc.text.char_to_byte(doc.selection.head) != offset
                        || items.is_empty()
                    {
                        continue;
                    }
                    let caret = doc.selection.head;
                    let line_start = doc.text.line_to_char(doc.text.char_to_line(caret));
                    let mut anchor = caret;
                    while anchor > line_start
                        && doc
                            .text
                            .char_at(anchor - 1)
                            .is_some_and(|c| c.is_alphanumeric() || c == '_')
                    {
                        anchor -= 1;
                    }
                    let items = items
                        .into_iter()
                        .map(|c| crate::session::supporting::StructuredCompletion {
                            label: c.label,
                            insert: c.insert,
                            kind: serde_json::from_value(serde_json::json!(c.kind))
                                .unwrap_or(ide_languages::lsp::lsp_types::CompletionItemKind::TEXT),
                            detail: c.detail,
                            documentation: None,
                            deprecated: false,
                        })
                        .collect();
                    self.start_structured_completion(id, caret - anchor, false, items);
                }
                Answer::Edits {
                    doc: id,
                    stamp,
                    edits,
                } => {
                    let Some(doc) = self.documents.get(&id) else {
                        continue;
                    };
                    if doc.revision().0 != stamp.revision {
                        self.notices.push(super::Notice::Info(
                            "The file changed while it was being formatted; format it again".into(),
                        ));
                        continue;
                    }
                    match edits {
                        Err(why) => self.notices.push(super::Notice::Warning(format!(
                            "The formatter's edits were refused: {why}"
                        ))),
                        Ok(edits) if edits.is_empty() => self
                            .notices
                            .push(super::Notice::Info("Already formatted".into())),
                        Ok(edits) => {
                            let text = &doc.text;
                            let edits = edits
                                .into_iter()
                                .map(|e| {
                                    (
                                        text.byte_to_char(e.range.start)
                                            ..text.byte_to_char(e.range.end),
                                        e.text,
                                    )
                                })
                                .collect();
                            if let Err(why) = self.replace_ranges(id, edits, "Format Document") {
                                self.notices.push(super::Notice::Warning(why));
                            }
                        }
                    }
                }
            }
        }
    }

    /// How analysis stands for a document, for the status bar and tests:
    /// the provider, whether it is off or unhealthy, and the retained
    /// state it holds.
    pub fn analysis_status(&self, id: DocumentId) -> Option<AnalysisStatus> {
        let state = self.analysis.docs.get(&id)?;
        Some(AnalysisStatus {
            provider: state.provider.to_string(),
            current: self.analysis_current(id).is_some(),
            serving: state.published,
            unhealthy: self.analysis.is_unhealthy(&state.provider),
            off: self.analysis.is_off(&state.provider),
            retained_bytes: self.analysis.retained_bytes(id),
        })
    }

    /// Tests and headless tools: wait until no analysis is waiting or
    /// running, applying results. `false` on timeout.
    pub fn wait_for_analysis(&mut self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        loop {
            self.analysis_tick(Instant::now());
            if !self.analysis.busy() {
                self.analysis_tick(Instant::now());
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Live analysis worker threads (tests).
    pub fn analysis_workers(&self) -> usize {
        self.analysis.workers()
    }

    /// Tests: a shorter analysis deadline.
    pub fn set_analysis_deadline(&mut self, deadline: Duration) {
        self.analysis.set_deadline(deadline);
    }
}

/// See [`Ide::analysis_status`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisStatus {
    pub provider: String,
    /// The stored analysis matches the text, settings and activation.
    pub current: bool,
    pub serving: Serving,
    /// A call is running past its deadline.
    pub unhealthy: bool,
    /// Switched off for this session after repeated failures.
    pub off: bool,
    pub retained_bytes: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precedence_is_decided_per_capability() {
        let none = |_: SemanticOp| false;
        let outline_only = |op: SemanticOp| op == SemanticOp::DocumentSymbols;
        let all = |_: SemanticOp| true;
        let on = Serving {
            diagnostics: true,
            outline: true,
            folds: true,
        };
        // No server: the analyser serves everything, unless told not to.
        assert_eq!(serving(AnalysisPreference::Auto, false, none), on);
        assert_eq!(
            serving(AnalysisPreference::Server, false, none),
            Serving::default()
        );
        // A server takes diagnostics and what it offers.
        assert_eq!(
            serving(AnalysisPreference::Auto, true, outline_only),
            Serving {
                diagnostics: false,
                outline: false,
                folds: true,
            }
        );
        // Merge keeps the analyser's diagnostics beside the server's.
        assert_eq!(
            serving(AnalysisPreference::Merge, true, all),
            Serving {
                diagnostics: true,
                outline: false,
                folds: false,
            }
        );
        // The analyser preference wins over a server.
        assert_eq!(serving(AnalysisPreference::Analyser, true, all), on);
    }

    #[test]
    fn settings_hashes_differ_by_value() {
        let a = settings_hash(&[("dialect".into(), "postgresql".into())]);
        let b = settings_hash(&[("dialect".into(), "tsql".into())]);
        assert_ne!(a, b);
        assert_eq!(settings_hash(&[]), settings_hash(&[]));
    }
}
