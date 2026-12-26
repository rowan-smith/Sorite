//! Tool calls that answer once something has happened (P4-034B).
//!
//! An agent that started work (a test run, a step in the debugger, a file
//! opening for analysis) would otherwise ask for its result again and
//! again, spending a call and an operation each time. A handler that has
//! nothing to say yet pends one [`Wait`] instead: the call stays in
//! flight, nothing polls on a timer, and every turn of the host looks at
//! whether the awaited state has arrived.
//!
//! A wait is one admitted call however long it takes. It is cancelled like
//! any call in flight (the person stops the run, the caller cancels, the
//! session ends), and it always ends: after [`WAIT_BOUND`] the handler
//! answers with the state as it is then, which says that it is not
//! finished.
//!
//! The answer is made by the handler itself, called again with
//! [`ToolSession::resumed`] true, so it reads the state of that moment and
//! not one captured when the call was made.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_ai::tools::{ToolInput, ToolLimits, ToolStart};
use ide_contracts::wire::AgentSessionId;

use crate::Ide;
use crate::ai_tools::ToolSession;
use crate::analysis_leases::Refresh;
use crate::capabilities::StartFn;
use crate::documents::{DiagnosticsFreshness, DocumentId};
use crate::session::{ProjectsState, SemanticStatus};

/// How long a call waits before it answers with the state as it is.
pub(crate) const WAIT_BOUND: Duration = Duration::from_secs(45);

/// The time limit, in seconds, of a tool whose calls may wait: above
/// [`WAIT_BOUND`], so a wait ends with an answer rather than an error.
pub(crate) const WAITING_TOOL_SECONDS: u64 = 60;

/// How often one waiting call asks a server for its check: again when
/// another file changed under it, but not for as long as somebody types.
const MAX_CHECKS: u8 = 3;

/// What a call waits for.
#[derive(Debug, Clone)]
pub(crate) enum WaitFor {
    /// The files the answer depends on are compared with, and if needed
    /// read again from, disk.
    Fresh(Refresh),
    /// The document's language server reported on its current text and,
    /// where it runs a check on saved files, that check (asked for when the
    /// server is ready, and again when a file changed meanwhile) has
    /// finished.
    Diagnosed {
        doc: DocumentId,
        refresh: Refresh,
        asked: u8,
    },
    /// The leased file is read; with `ready`, also until waiting longer
    /// would not improve its analysis.
    Analysis { path: PathBuf, ready: bool },
    /// The project files are read again.
    Projects,
    /// The agent session's test run (and its coverage step) finished.
    TestRun { session: AgentSessionId, run: u64 },
    /// A debugger read has its data; for `stops`, a report arrived or none
    /// is owed any more.
    Debugger {
        session: AgentSessionId,
        asked: crate::agent_observe::ObserveRequest,
    },
    /// The person decided on the HTTP request.
    HttpApproval {
        session: AgentSessionId,
        approval: u64,
    },
    HttpResult {
        session: AgentSessionId,
        exchange: u64,
    },
    /// What a build would run is known.
    BuildPlan {
        session: AgentSessionId,
        approval: u64,
    },
    /// The person decided on the build.
    BuildApproval {
        session: AgentSessionId,
        approval: u64,
    },
    /// The build ended and its program was looked at.
    Build { session: AgentSessionId, build: u64 },
    /// The program was looked at.
    Program {
        session: AgentSessionId,
        configuration: String,
    },
    Profile {
        session: AgentSessionId,
        capture: u64,
    },
    Artifact {
        session: AgentSessionId,
        artifact: u64,
    },
}

/// A call in flight that answers when `what` has happened.
#[derive(Debug)]
pub(crate) struct Wait {
    pub(crate) what: WaitFor,
    pub(crate) until: Instant,
    /// The agent session and generation the call was admitted under. An
    /// interrupt, a take-over or the session's end moves it on, and nothing
    /// of the session is then delivered to the call.
    pub(crate) admitted: Option<crate::access::AgentBinding>,
    pub(crate) input: ToolInput,
    pub(crate) limits: ToolLimits,
    pub(crate) start: StartFn,
}

impl Wait {
    /// Whether the session that admitted the call has moved on since.
    pub(crate) fn revoked(&self, ide: &Ide) -> bool {
        self.admitted.is_some_and(|b| {
            ide.agent_session(b.session)
                .is_none_or(|s| s.generation != b.generation)
        })
    }
}

impl WaitFor {
    /// Why no answer may be given even now that the wait has ended: it
    /// could be about text that is no longer on disk.
    pub(crate) fn unverified(&mut self, ide: &mut Ide) -> Option<String> {
        let (WaitFor::Fresh(refresh) | WaitFor::Diagnosed { refresh, .. }) = self else {
            return None;
        };
        if !ide.refresh_done(refresh) {
            return Some(
                "the open files could not be compared with disk in time: ask again".into(),
            );
        }
        let name = ide.refresh_failed(refresh)?;
        Some(format!(
            "{name} changed on disk and could not be read: ask again"
        ))
    }

    /// Whether the awaited state arrived. State that is gone (a closed
    /// file, a session that ended) counts: the handler then says why.
    pub(crate) fn arrived(&mut self, ide: &mut Ide) -> bool {
        match self {
            WaitFor::Fresh(refresh) => ide.refresh_done(refresh),
            WaitFor::Diagnosed {
                doc,
                refresh,
                asked,
            } => {
                if !ide.refresh_done(refresh) || !ide.diagnosed(*doc) {
                    return false;
                }
                let due = *asked == 0 || (*asked < MAX_CHECKS && ide.save_check_outdated(*doc));
                if due && ide.analysis_state(*doc).settled {
                    *asked += 1;
                    ide.request_save_check(*doc);
                }
                *asked > 0 && !ide.save_check_running(*doc)
            }
            WaitFor::Analysis { path, ready } => {
                if ide.analysis_loading(path) {
                    return false;
                }
                let doc = ide.documents().find(|d| d.path == *path).map(|d| d.id);
                !*ready || doc.is_none_or(|id| ide.analysis_state(id).settled)
            }
            WaitFor::Projects => match ide.projects() {
                ProjectsState::Discovering => false,
                // A project file changed during the read, which was
                // dropped: read again rather than answer without it.
                ProjectsState::NotRequested => ide.request_projects().is_err(),
                _ => true,
            },
            WaitFor::TestRun { session, run } => ide.agent_test_settled(*session, *run),
            WaitFor::Debugger { session, asked } => ide.agent_observe_arrived(*session, asked),
            WaitFor::HttpApproval { session, approval } => {
                ide.agent_http_decided(*session, *approval)
            }
            WaitFor::HttpResult { session, exchange } => {
                ide.agent_http_finished(*session, *exchange)
            }
            WaitFor::BuildPlan { session, approval } => ide.agent_build_read(*session, *approval),
            WaitFor::BuildApproval { session, approval } => {
                ide.agent_build_decided(*session, *approval)
            }
            WaitFor::Build { session, build } => ide.agent_build_settled(*session, *build),
            WaitFor::Program {
                session,
                configuration,
            } => ide.agent_program_seen(*session, configuration).is_some(),
            WaitFor::Profile { session, capture } => ide.agent_profile_finished(*session, *capture),
            WaitFor::Artifact { session, artifact } => {
                ide.agent_artifact_finished(*session, *artifact)
            }
        }
    }
}

impl Ide {
    /// Whether the language server reported on document `id`'s current
    /// text, or is not going to.
    fn diagnosed(&self, id: DocumentId) -> bool {
        use ide_languages::lsp::ServiceState;
        let Some(doc) = self.document(id) else {
            return true;
        };
        if doc.diagnostics_freshness != DiagnosticsFreshness::None {
            return true;
        }
        match self.language_status(id).semantic {
            SemanticStatus::Service {
                state: ServiceState::Running | ServiceState::Starting | ServiceState::Crashed { .. },
                ..
            } => false,
            _ => self.analysis_state(id).settled,
        }
    }
}

impl ToolSession<'_> {
    /// Answer call `call` when `what` has happened, or after
    /// [`WAIT_BOUND`], by calling `start` again with the same input.
    pub(crate) fn wait_for(
        &mut self,
        call: u64,
        what: WaitFor,
        input: &ToolInput,
        limits: &ToolLimits,
        start: StartFn,
    ) -> ToolStart {
        // A tool with a shorter time limit answers within it.
        // A build has a time limit of its own, which the person set: it ends
        // with its result, not with a question to ask again.
        let bound = if matches!(what, WaitFor::Build { .. }) {
            limits.timeout.mul_f32(0.95)
        } else {
            self.ide.tool_wait_bound().min(limits.timeout.mul_f32(0.75))
        };
        let until = Instant::now() + bound;
        self.ide.wake_waiting_call_at(until);
        self.tools.pend_wait(
            call,
            Wait {
                what,
                until,
                admitted: self.tools.context().agent_session(),
                input: input.clone(),
                limits: *limits,
                start,
            },
        );
        ToolStart::Pending
    }
}
