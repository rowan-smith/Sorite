//! Files opened for analysis without an editor tab (P4-034B).
//!
//! An agent that wants a semantic answer about a file nobody has open
//! takes a *lease* on it. The file is then an ordinary document of the
//! core: the same snapshot, syntax worker and shared language server the
//! editor uses. A lease adds no document store and starts no server of its
//! own; it only decides who keeps a document open.
//!
//! A document a lease opened is *analysis-only* until a person opens it or
//! it gets unsaved changes. Analysis-only documents have no tab, are not
//! "open editors", raise no notices, and always hold what is on disk: file
//! reads and proposals treat them as the closed files they are for people.
//! When the last lease ends, a document that is still analysis-only is
//! closed; any other is left alone.
//!
//! Leases are bounded in number, file size, idle time and total time, end
//! with their holder (a finished, stopped or cancelled run), and end when
//! their folder closes or loses a permission.

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_contracts::CancelToken;
use ide_languages::lsp::{CheckState, Readiness, ServiceState};

use crate::access::{CallContext, Caller};
use crate::background::Job;
use crate::capabilities::caller_key;
use crate::documents::{DocumentId, OpenDocument, OpenError};
use crate::session::{Ide, PendingJob, ProjectsState, SemanticStatus};
use crate::trust::Permission;

/// Bounds on analysis leases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaseLimits {
    /// Files one caller may hold.
    pub per_caller: usize,
    /// Files held by all callers together.
    pub total: usize,
    /// Largest file, in bytes (the limit agents' file reads have).
    pub file_bytes: usize,
    /// A lease nobody used for this long ends.
    pub idle: Duration,
    /// A lease ends this long after it was taken, used or not.
    pub lifetime: Duration,
}

impl Default for LeaseLimits {
    fn default() -> Self {
        Self {
            per_caller: 8,
            total: 32,
            file_bytes: 256 * 1024,
            idle: Duration::from_secs(5 * 60),
            lifetime: Duration::from_secs(30 * 60),
        }
    }
}

/// Ended leases whose reason is kept, for the holder's next question.
const MAX_ENDED: usize = 32;

/// One caller's hold on a file.
#[derive(Debug)]
struct Holder {
    key: String,
    cancel: CancelToken,
    /// Sorite's own agent run seen live at least once: the hold ends when
    /// it is not any more.
    seen_live: bool,
    taken: Instant,
    used: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LeaseDocument {
    /// To be read from disk (again, after a person closed the document).
    Wanted,
    Loading,
    Open(DocumentId),
}

#[derive(Debug)]
struct Lease {
    document: LeaseDocument,
    holders: Vec<Holder>,
}

/// The leases of one session.
#[derive(Debug, Default)]
pub struct AnalysisLeases {
    limits: LeaseLimits,
    leases: BTreeMap<PathBuf, Lease>,
    /// Documents only leases keep open.
    owned: HashSet<DocumentId>,
    /// Holder, file and why its lease ended, newest last.
    ended: VecDeque<(String, PathBuf, String)>,
    /// When waiting tool calls want to be asked again at the latest.
    wakes: BTreeSet<Instant>,
    /// Another bound than [`crate::tool_waits::WAIT_BOUND`] (tests).
    wait_bound: Option<Duration>,
}

/// A lease, for people and tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseInfo {
    pub path: PathBuf,
    pub holders: Vec<String>,
    pub document: Option<DocumentId>,
    /// Only leases keep the document open.
    pub analysis_only: bool,
}

/// What a language server is doing, in one word for a caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticPhase {
    /// It could answer and has not been started.
    Inactive,
    Starting,
    /// It runs and still reads the project: answers may leave things out.
    Indexing,
    /// It has read the project it loaded.
    Ready,
    /// It answers and does not say how much it has read.
    Unverified,
    /// It will not answer: none is configured, it is off or it failed.
    Unavailable,
}

impl SemanticPhase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Inactive => "inactive",
            Self::Starting => "starting",
            Self::Indexing => "indexing",
            Self::Ready => "ready",
            Self::Unverified => "answering, completeness unknown",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Where a leased file's analysis stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisState {
    pub phase: SemanticPhase,
    /// Nothing more is expected to change by waiting.
    pub settled: bool,
    /// For the caller: what answers, and how far it can be relied on.
    pub text: String,
}

impl AnalysisState {
    fn settled(phase: SemanticPhase, text: impl Into<String>) -> Self {
        Self {
            phase,
            settled: true,
            text: text.into(),
        }
    }

    fn waiting(phase: SemanticPhase, text: impl Into<String>) -> Self {
        Self {
            phase,
            settled: false,
            text: text.into(),
        }
    }
}

/// The name a caller's leases are kept under. The provider is part of it:
/// Sorite's own runs and external ones are numbered separately.
pub(crate) fn holder_key(cx: &CallContext) -> String {
    match cx.origin() {
        Caller::Agent { provider, .. } => format!("{}:{provider}", caller_key(cx.origin())),
        other => caller_key(other),
    }
}

/// Why a leased file could not be read, for the agent: without the full
/// path, which names the person's folders.
pub(crate) fn open_failure(err: &OpenError) -> String {
    match err {
        OpenError::Io { message, .. } => format!("the file cannot be read ({message})"),
        OpenError::Unsupported { source, .. } => source.to_string(),
        OpenError::IsDirectory { .. } | OpenError::NotRegular { .. } => {
            "it is not a regular file".into()
        }
        OpenError::Target { error, .. } => error.to_string(),
    }
}

/// The open files an answer depends on, being compared with disk.
#[derive(Debug, Clone, Default)]
pub(crate) struct Refresh {
    /// Not started: the worker's queue was full, or older work on the file
    /// has not ended.
    left: Vec<DocumentId>,
    asked: Vec<DocumentId>,
}

impl Ide {
    /// Whether only analysis leases keep document `id` open: it has no
    /// tab, and people did not open it.
    pub fn is_analysis_only(&self, id: DocumentId) -> bool {
        self.analysis_leases.owned.contains(&id)
    }

    /// The documents people have open: every document but those only
    /// analysis leases hold.
    pub fn editor_documents(&self) -> impl Iterator<Item = &OpenDocument> {
        self.documents()
            .filter(|d| !self.analysis_leases.owned.contains(&d.id))
    }

    /// The current leases, by path.
    pub fn analysis_leases(&self) -> Vec<LeaseInfo> {
        self.analysis_leases
            .leases
            .iter()
            .map(|(path, lease)| {
                let document = match lease.document {
                    LeaseDocument::Open(id) => Some(id),
                    _ => None,
                };
                LeaseInfo {
                    path: path.clone(),
                    holders: lease.holders.iter().map(|h| h.key.clone()).collect(),
                    document,
                    analysis_only: document.is_some_and(|id| self.is_analysis_only(id)),
                }
            })
            .collect()
    }

    pub fn analysis_lease_limits(&self) -> LeaseLimits {
        self.analysis_leases.limits
    }

    /// Other bounds (tests).
    #[doc(hidden)]
    pub fn set_analysis_lease_limits(&mut self, limits: LeaseLimits) {
        self.analysis_leases.limits = limits;
    }

    /// Hold `path` (a file inside an open folder, already checked for
    /// sharing and exclusions) open for analysis as `cx`. Taking a lease
    /// again renews it.
    pub(crate) fn analysis_lease(
        &mut self,
        cx: &CallContext,
        path: &Path,
        now: Instant,
    ) -> Result<(), String> {
        // Semantic answers come from a language server, which runs only in
        // a folder allowed to execute.
        self.authorize_in(Permission::WorkspaceExecution, path)?;
        self.target_ready(path).map_err(|e| e.to_string())?;
        let key = holder_key(cx);
        let limits = self.analysis_leases.limits;
        let leases = &mut self.analysis_leases.leases;
        let holds = |l: &Lease| l.holders.iter().any(|h| h.key == key);
        if !leases.get(path).is_some_and(holds) {
            let mine = leases.values().filter(|l| holds(l)).count();
            if mine >= limits.per_caller {
                return Err(format!(
                    "{mine} files are already open for analysis, the most one caller may hold: release one first"
                ));
            }
            if !leases.contains_key(path) && leases.len() >= limits.total {
                return Err(format!(
                    "{} files are already open for analysis, the most at once: try again when some are released",
                    leases.len()
                ));
            }
        }
        let open = self
            .documents
            .values()
            .find(|d| d.path == path)
            .map(|d| d.id);
        let state = &mut self.analysis_leases;
        state.ended.retain(|(k, p, _)| *k != key || p != path);
        let lease = state
            .leases
            .entry(path.to_path_buf())
            .or_insert_with(|| Lease {
                document: open.map_or(LeaseDocument::Wanted, LeaseDocument::Open),
                holders: Vec::new(),
            });
        match lease.holders.iter_mut().find(|h| h.key == key) {
            Some(holder) => {
                holder.used = now;
                holder.cancel = cx.cancel().clone();
            }
            None => lease.holders.push(Holder {
                key,
                cancel: cx.cancel().clone(),
                seen_live: false,
                taken: now,
                used: now,
            }),
        }
        self.analysis_load_wanted();
        Ok(())
    }

    /// `cx` used `path`: its lease, if it has one, is not idle.
    pub(crate) fn analysis_used(&mut self, cx: &CallContext, path: &Path) {
        if self.analysis_leases.leases.is_empty() {
            return;
        }
        let key = holder_key(cx);
        if let Some(lease) = self.analysis_leases.leases.get_mut(path)
            && let Some(holder) = lease.holders.iter_mut().find(|h| h.key == key)
        {
            holder.used = Instant::now();
        }
    }

    /// End `cx`'s lease on `path`. `false` when it had none.
    pub(crate) fn analysis_release(&mut self, cx: &CallContext, path: &Path) -> bool {
        let key = holder_key(cx);
        let before = self.analysis_holds();
        self.analysis_end_where(|p, h| (p == path && h.key == key).then(|| "released".into()));
        self.analysis_holds() != before
    }

    fn analysis_holds(&self) -> usize {
        self.analysis_leases
            .leases
            .values()
            .map(|l| l.holders.len())
            .sum()
    }

    /// End the lease on every file `under` selects (a closed folder, a
    /// withdrawn permission).
    pub(crate) fn analysis_end_paths(&mut self, under: impl Fn(&Path) -> bool, why: &str) {
        self.analysis_end_where(|path, _| under(path).then(|| why.to_owned()));
    }

    /// Why `cx`'s lease on `path` ended, when it did lately.
    pub(crate) fn analysis_ended(&self, cx: &CallContext, path: &Path) -> Option<&str> {
        let key = holder_key(cx);
        self.analysis_leases
            .ended
            .iter()
            .rev()
            .find(|(k, p, _)| *k == key && p == path)
            .map(|(_, _, why)| why.as_str())
    }

    /// Drop every hold `ends` gives a reason for; close documents no lease
    /// and nobody else needs any more.
    fn analysis_end_where(&mut self, ends: impl Fn(&Path, &Holder) -> Option<String>) {
        let state = &mut self.analysis_leases;
        if state.leases.is_empty() {
            return;
        }
        let mut close = Vec::new();
        let ended = &mut state.ended;
        state.leases.retain(|path, lease| {
            lease.holders.retain(|holder| match ends(path, holder) {
                Some(why) => {
                    let entry = (holder.key.clone(), path.clone(), why);
                    crate::bounded::push(ended, MAX_ENDED, entry);
                    false
                }
                None => true,
            });
            if lease.holders.is_empty()
                && let LeaseDocument::Open(id) = lease.document
            {
                close.push(id);
            }
            !lease.holders.is_empty()
        });
        for id in close {
            // Removed first: closing never reopens it for a lease.
            if self.analysis_leases.owned.remove(&id) {
                // Refused when it has unsaved changes: then it is someone's.
                let _ = self.close_document(id, false);
            }
        }
    }

    /// Someone other than a lease needs document `id`: a person opened it,
    /// or it has unsaved changes. Leases no longer close it.
    pub(crate) fn analysis_adopt(&mut self, id: DocumentId) {
        if self.analysis_leases.owned.remove(&id) {
            // What a person's open does and a lease's does not.
            self.document_opened_by_person(id);
        }
    }

    /// Document `id` at `path` was closed. A lease that still needs it
    /// reads the file again: the closed one may have held discarded edits.
    pub(crate) fn analysis_document_closed(&mut self, id: DocumentId) {
        self.analysis_leases.owned.remove(&id);
        for lease in self.analysis_leases.leases.values_mut() {
            if lease.document == LeaseDocument::Open(id) {
                lease.document = LeaseDocument::Wanted;
            }
        }
    }

    /// Read the files leases want, in the background.
    fn analysis_load_wanted(&mut self) {
        let wanted: Vec<PathBuf> = self
            .analysis_leases
            .leases
            .iter()
            .filter(|(_, l)| l.document == LeaseDocument::Wanted)
            .map(|(p, _)| p.clone())
            .collect();
        for path in wanted {
            let open = self
                .documents
                .values()
                .find(|d| d.path == path)
                .map(|d| d.id);
            let document = match open {
                Some(id) => LeaseDocument::Open(id),
                None => {
                    let job = Job::Open {
                        path: path.clone(),
                        limit: self.analysis_leases.limits.file_bytes,
                    };
                    // Busy: asked again when a job ends.
                    let Ok(job) = self.background.submit(job) else {
                        return;
                    };
                    self.jobs.insert(
                        job,
                        PendingJob::Analyse {
                            epoch: self.workspace_epoch,
                            path: path.clone(),
                        },
                    );
                    LeaseDocument::Loading
                }
            };
            if let Some(lease) = self.analysis_leases.leases.get_mut(&path) {
                lease.document = document;
            }
        }
    }

    /// A lease's file was read.
    pub(crate) fn analysis_loaded(
        &mut self,
        path: &Path,
        result: Result<(PathBuf, ide_text::Document, crate::documents::Fingerprint), OpenError>,
    ) {
        if self
            .analysis_leases
            .leases
            .get(path)
            .is_none_or(|l| l.document != LeaseDocument::Loading)
        {
            return; // released, or its folder closed, meanwhile
        }
        let (canonical, text, fingerprint) = match result {
            Ok(read) => read,
            Err(err) => return self.analysis_end_paths(|p| p == path, &open_failure(&err)),
        };
        if canonical != path {
            return self
                .analysis_end_paths(|p| p == path, "the path is a link, which is never followed");
        }
        let id = match self.documents.values().find(|d| d.path == path) {
            Some(doc) => doc.id, // opened by a person meanwhile
            None => {
                let id = self.insert_analysis_document(canonical, text, fingerprint);
                self.analysis_leases.owned.insert(id);
                id
            }
        };
        if let Some(lease) = self.analysis_leases.leases.get_mut(path) {
            lease.document = LeaseDocument::Open(id);
        }
    }

    /// The file of an analysis-only document is gone, replaced, too large
    /// or unreadable: its leases end.
    pub(crate) fn analysis_file_lost(&mut self, id: DocumentId, why: &str) {
        let Some(path) = self.documents.get(&id).map(|d| d.path.clone()) else {
            return;
        };
        self.analysis_end_paths(|p| p == path, why);
    }

    /// End leases whose holder is gone or whose time is up, and read what
    /// the others want.
    pub(crate) fn analysis_leases_tick(&mut self, now: Instant) {
        self.analysis_leases.wakes.retain(|w| *w > now);
        if self.analysis_leases.leases.is_empty() {
            return;
        }
        let live: HashSet<String> = self
            .ai
            .as_ref()
            .map(|ai| ai.live_run_contexts().iter().map(holder_key).collect())
            .unwrap_or_default();
        for lease in self.analysis_leases.leases.values_mut() {
            for holder in &mut lease.holders {
                holder.seen_live |= live.contains(&holder.key);
            }
        }
        let limits = self.analysis_leases.limits;
        // A renamed document is another file than the one leased.
        let moved: HashSet<PathBuf> = self
            .analysis_leases
            .leases
            .iter()
            .filter(|(path, lease)| {
                matches!(lease.document, LeaseDocument::Open(id)
                    if self.documents.get(&id).is_some_and(|d| d.path != **path))
            })
            .map(|(path, _)| path.clone())
            .collect();
        self.analysis_end_where(|path, h| {
            if h.cancel.is_cancelled() || (h.seen_live && !live.contains(&h.key)) {
                Some("its run ended".into())
            } else if moved.contains(path) {
                Some("the file was renamed or moved".into())
            } else if now.duration_since(h.taken) >= limits.lifetime {
                Some("it reached its longest duration".into())
            } else if now.duration_since(h.used) >= limits.idle {
                Some("it was not used for a while".into())
            } else {
                None
            }
        });
        self.analysis_load_wanted();
    }

    /// When a lease next runs out, or a waiting call is due.
    pub(crate) fn analysis_deadline(&self) -> Option<Instant> {
        let limits = self.analysis_leases.limits;
        self.analysis_leases
            .leases
            .values()
            .flat_map(|l| &l.holders)
            .map(|h| (h.taken + limits.lifetime).min(h.used + limits.idle))
            .chain(self.analysis_leases.wakes.first().copied())
            .min()
    }

    /// How long a waiting tool call waits.
    pub(crate) fn tool_wait_bound(&self) -> Duration {
        self.analysis_leases
            .wait_bound
            .unwrap_or(crate::tool_waits::WAIT_BOUND)
    }

    /// Let waiting tool calls answer after `bound` (tests).
    #[doc(hidden)]
    pub fn set_tool_wait_bound(&mut self, bound: Duration) {
        self.analysis_leases.wait_bound = Some(bound);
    }

    /// Poll at `at` at the latest: a tool call waits until then.
    pub(crate) fn wake_waiting_call_at(&mut self, at: Instant) {
        self.analysis_leases.wakes.insert(at);
    }

    /// Whether `path`'s lease is still reading the file.
    pub(crate) fn analysis_loading(&self, path: &Path) -> bool {
        self.analysis_leases
            .leases
            .get(path)
            .is_some_and(|l| !matches!(l.document, LeaseDocument::Open(_)))
    }

    /// What answers semantic questions about document `id` now, and
    /// whether waiting could change that.
    pub fn analysis_state(&self, id: DocumentId) -> AnalysisState {
        let status = self.language_status(id);
        let language = &status.language;
        match status.semantic {
            SemanticStatus::NoServer => AnalysisState::settled(
                SemanticPhase::Unavailable,
                format!(
                    "no language server is configured for {language}: definitions and references are not available"
                ),
            ),
            SemanticStatus::DisabledByProfile { server } => AnalysisState::settled(
                SemanticPhase::Unavailable,
                format!("{server} is off in the current profile"),
            ),
            SemanticStatus::LargeDocument { server } => AnalysisState::settled(
                SemanticPhase::Unavailable,
                format!("the file is too large for {server}"),
            ),
            SemanticStatus::OutsideWorkspace => AnalysisState::settled(
                SemanticPhase::Unavailable,
                "the file is outside the open folders",
            ),
            SemanticStatus::RestrictedWorkspace { server } => AnalysisState::settled(
                SemanticPhase::Unavailable,
                format!("{server} does not run: the folder is not trusted"),
            ),
            SemanticStatus::Service { server, state, .. } => match state {
                ServiceState::Running => match self.document_readiness(id).map(|r| r.state) {
                    Some(Readiness::Ready) => {
                        AnalysisState::settled(SemanticPhase::Ready, format!("{server} is ready"))
                    }
                    Some(Readiness::Loading(doing)) => AnalysisState::waiting(
                        SemanticPhase::Indexing,
                        format!(
                            "{server} is still loading ({doing}): answers may leave things out"
                        ),
                    ),
                    Some(Readiness::Unverified(why)) => AnalysisState::settled(
                        SemanticPhase::Unverified,
                        format!(
                            "{server} answers, but Sorite cannot tell whether it has read the whole project ({why})"
                        ),
                    ),
                    None => AnalysisState::waiting(
                        SemanticPhase::Starting,
                        format!("{server} is starting"),
                    ),
                },
                ServiceState::Starting => {
                    AnalysisState::waiting(SemanticPhase::Starting, format!("{server} is starting"))
                }
                ServiceState::Crashed { message } => AnalysisState::waiting(
                    SemanticPhase::Starting,
                    format!("{server} crashed and will restart ({message})"),
                ),
                ServiceState::Failed { message } => AnalysisState::settled(
                    SemanticPhase::Unavailable,
                    format!("{server} stopped: {message}"),
                ),
                // Attached once discovery names the project's root.
                _ if matches!(self.projects, ProjectsState::Discovering) => AnalysisState::waiting(
                    SemanticPhase::Starting,
                    "the projects are still being discovered",
                ),
                _ => AnalysisState::settled(
                    SemanticPhase::Inactive,
                    format!("{server} is not running"),
                ),
            },
        }
    }

    /// Have the check that document `id`'s server runs on saved files
    /// (contract 3.31) look at the files as they are now. Returns whether
    /// one was asked for: not for a server without such a check, one that
    /// is not running, or a document with unsaved changes, whose text is
    /// not what the check would read.
    ///
    /// The server runs it as it does after a save, and only in a folder
    /// whose trust already lets it.
    pub(crate) fn request_save_check(&mut self, id: DocumentId) -> bool {
        let Some(doc) = self.documents.get(&id).filter(|d| !d.is_dirty()) else {
            return false;
        };
        let (Some(key), Some(uri)) = (&doc.service, &doc.uri) else {
            return false;
        };
        if self.services.save_check(key).is_none() {
            return false;
        }
        self.services.save_document(key, uri);
        true
    }

    /// Whether a file on disk or in the editor changed after that check was
    /// asked for, so that it has to be asked for again.
    pub(crate) fn save_check_outdated(&self, id: DocumentId) -> bool {
        self.documents
            .get(&id)
            .filter(|d| !d.is_dirty())
            .and_then(|d| self.services.save_check(d.service.as_ref()?))
            .is_some_and(|(state, _)| state == CheckState::Outdated)
    }

    /// Whether that check has not finished, or its answer is still coming.
    pub(crate) fn save_check_running(&self, id: DocumentId) -> bool {
        let Some((key, uri)) = self
            .documents
            .get(&id)
            .and_then(|d| Some((d.service.as_ref()?, d.uri.as_ref()?)))
        else {
            return false;
        };
        self.services.awaits_diagnostics(key, uri)
            || self
                .services
                .save_check(key)
                .is_some_and(|(state, _)| state == CheckState::Running)
    }

    /// What the problems known for document `id` leave out because its
    /// server's check has not covered the current text; `None` when
    /// nothing.
    pub(crate) fn save_check_gap(&self, id: DocumentId) -> Option<String> {
        let doc = self.documents.get(&id)?;
        let (state, name) = self.services.save_check(doc.service.as_ref()?)?;
        let why = match state {
            CheckState::Running => format!("`{name}` is still running"),
            CheckState::Outdated if doc.is_dirty() => format!(
                "`{name}` checks saved files, and this one has unsaved changes in the editor"
            ),
            CheckState::Outdated => {
                format!("`{name}` has not run since a file changed; ask with `wait` to have it run")
            }
            CheckState::Done => return None,
        };
        Some(format!(
            "{why}. Until it has, problems only it finds are missing here."
        ))
    }

    /// Before an answer about document `id`: what has to be compared with
    /// disk. That is every open file the same language server answers
    /// from, because its answer about one file depends on the others. A
    /// document with unsaved changes is analysed as it is in the editor.
    pub(crate) fn refresh_from_disk(&mut self, id: DocumentId) -> Refresh {
        let service = self.documents.get(&id).and_then(|d| d.service.as_ref());
        let left = self
            .documents
            .values()
            .filter(|d| d.id == id || (service.is_some() && d.service.as_ref() == service))
            .filter(|d| !d.is_dirty() && d.fingerprint.is_some())
            .map(|d| d.id)
            .collect();
        let mut refresh = Refresh {
            left,
            asked: Vec::new(),
        };
        self.refresh_done(&mut refresh);
        refresh
    }

    /// Start the comparisons that can start now, on a worker; whether all
    /// have ended and what changed has been read. One that was running
    /// before the question may have looked before the change, so it does
    /// not count.
    pub(crate) fn refresh_done(&mut self, refresh: &mut Refresh) -> bool {
        let busy: HashSet<_> = self.jobs.values().filter_map(|j| j.document()).collect();
        let free: HashSet<_> = refresh
            .left
            .iter()
            .copied()
            .filter(|id| !busy.contains(id))
            .collect();
        self.check_documents_async(&free);
        let (started, left) = std::mem::take(&mut refresh.left)
            .into_iter()
            .filter(|id| self.documents.get(id).is_some_and(|d| !d.is_dirty()))
            .partition(|id| free.contains(id) && self.document_refreshing(*id));
        refresh.left = left;
        refresh.asked.extend::<Vec<_>>(started);
        refresh.left.is_empty() && !refresh.asked.iter().any(|id| self.document_refreshing(*id))
    }

    /// The name of a compared file whose text on disk could not be read
    /// into its document: an answer would be about older text.
    pub(crate) fn refresh_failed(&self, refresh: &Refresh) -> Option<String> {
        refresh
            .asked
            .iter()
            .filter_map(|id| self.documents.get(id))
            .find(|d| {
                !d.is_dirty()
                    && d.disk_state == crate::documents::DiskState::ModifiedOnDisk
                    && d.external.is_none()
            })
            .map(|d| d.file_name())
    }

    /// Whether document `id` is being compared with, or read from, disk.
    pub(crate) fn document_refreshing(&self, id: DocumentId) -> bool {
        self.jobs.values().any(|job| {
            matches!(job, PendingJob::Probe { doc, .. } | PendingJob::Reload { doc, .. } if *doc == id)
        })
    }
}
