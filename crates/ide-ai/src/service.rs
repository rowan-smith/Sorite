//! The AI service: routing, permission checks, scheduling and audit in one
//! place, used by the host through [`AiHost`].
//!
//! Flow: [`AiService::prepare`] builds the exact request and its preview
//! without any network traffic. [`AiService::send`] is the user's approval
//! of that preview: it re-checks the switch, configuration, workspace,
//! permission epoch and sharing permission, records a single-use grant for
//! exactly that request, creates the provider client on first use and
//! schedules the job. [`AiService::poll`] re-checks the host before every
//! delivery and cancels work whose permission ended.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::host::{AiHost, ContextRequest};
use crate::permission::{Denied, GrantId, Grants, Need, Operation, PathScope, WorkspaceScope};
use crate::registry::{AiRegistry, Purpose, ResolvedRoute};
use crate::{AiAction, AiContext, AiError, AiEvent, AiJob, AiLimits, AiProvider, AiRequest};

/// Interactive requests are ones the user is waiting for; background ones
/// (future automatic completion) run with lower limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Interactive,
    Background,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchedulerLimits {
    pub interactive: usize,
    pub background: usize,
    /// Accepted requests waiting for a slot.
    pub max_queued: usize,
    /// Whole-request deadline, from start to terminal event.
    pub total_deadline: Duration,
    /// Bounded audit history.
    pub max_audit: usize,
    /// Chunks waiting for the host per request.
    pub max_queued_events: usize,
    /// Retries of a failure that happened before any output.
    pub max_retries: u32,
    pub retry_backoff: Duration,
}

impl Default for SchedulerLimits {
    fn default() -> Self {
        Self {
            interactive: 2,
            background: 1,
            max_queued: 4,
            total_deadline: Duration::from_secs(180),
            max_audit: 200,
            max_queued_events: 64,
            max_retries: 1,
            retry_backoff: Duration::from_millis(500),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AiJobId(u64);

/// A request ready for the user's approval. Its preview is exactly what is
/// sent.
#[derive(Debug, Clone)]
pub struct Prepared {
    pub request: AiRequest,
    pub route: ResolvedRoute,
    pub scope: WorkspaceScope,
    pub operation: Operation,
    paths: Vec<PathBuf>,
    pub kind: JobKind,
}

impl Prepared {
    pub fn preview(&self) -> String {
        self.request.preview()
    }
}

/// One line of the audit log. Holds no request text and no secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRecord {
    pub job: AiJobId,
    pub at: Instant,
    pub operation: Operation,
    pub route: String,
    pub endpoint: String,
    pub bytes_sent: usize,
    pub grant: Option<GrantId>,
    pub outcome: String,
}

struct Running {
    job: Option<AiJob>,
    pending: Option<(Arc<dyn AiProvider>, AiRequest, AiLimits)>,
    kind: JobKind,
    scope: WorkspaceScope,
    deadline: Option<Instant>,
    audit: usize,
}

pub struct AiService {
    registry: AiRegistry,
    grants: Grants,
    limits: SchedulerLimits,
    jobs: BTreeMap<AiJobId, Running>,
    queue: VecDeque<AiJobId>,
    audit: VecDeque<AuditRecord>,
    audit_base: usize,
    next_job: u64,
    waker: Arc<dyn Fn() + Send + Sync>,
}

impl std::fmt::Debug for AiService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiService")
            .field("registry", &self.registry)
            .field("grants", &self.grants.len())
            .field("jobs", &self.jobs.len())
            .finish()
    }
}

impl AiService {
    /// No network traffic and no client creation happen here.
    pub fn new(
        registry: AiRegistry,
        limits: SchedulerLimits,
        waker: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self {
            registry,
            grants: Grants::default(),
            limits,
            jobs: BTreeMap::new(),
            queue: VecDeque::new(),
            audit: VecDeque::new(),
            audit_base: 0,
            next_job: 0,
            waker,
        }
    }

    pub fn registry(&self) -> &AiRegistry {
        &self.registry
    }

    pub fn is_enabled(&self) -> bool {
        self.registry.is_enabled()
    }

    /// The global switch. Turning AI off cancels every request and refuses
    /// new ones until it is turned on again.
    pub fn set_enabled(&mut self, enabled: bool) {
        if !enabled {
            self.cancel_all();
            self.grants.revoke_all();
        }
        self.registry.set_enabled(enabled);
    }

    /// Replace the configuration. Running requests are cancelled and
    /// earlier previews can no longer be sent.
    pub fn set_config(&mut self, config: crate::registry::AiConfig) -> Result<(), AiError> {
        self.registry.set_config(config)?;
        self.cancel_all();
        self.grants.revoke_all();
        Ok(())
    }

    /// Build the request for `action` and its exact preview. No network.
    pub fn prepare(
        &self,
        host: &dyn AiHost,
        purpose: Purpose,
        action: AiAction,
        context: &ContextRequest,
    ) -> Result<Prepared, AiError> {
        let route = self.registry.route(purpose)?;
        host.sharing_allowed()
            .map_err(|e| AiError::Denied(e.to_string()))?;
        let scope = host
            .ai_scope()
            .ok_or_else(|| AiError::Denied("no workspace is open".into()))?;
        let item = host
            .ai_context(context)
            .map_err(|e| AiError::Denied(e.to_string()))?;
        let context =
            AiContext::for_selection(item.file_name.as_deref(), &item.language, &item.text)
                .map_err(|e| AiError::NotConfigured(e.to_string()))?;
        if context.selection.chars().count() > route.limits.max_context_chars {
            return Err(AiError::NotConfigured(format!(
                "the selection is larger than {} allows",
                route.route
            )));
        }
        Ok(Prepared {
            request: AiRequest::new(action, context),
            route,
            scope,
            operation: Operation::ShareSelection,
            paths: item.path.into_iter().collect(),
            kind: JobKind::Interactive,
        })
    }

    /// Send a prepared request: the user approved its preview. Every
    /// condition is checked again here.
    pub fn send(
        &mut self,
        host: &dyn AiHost,
        prepared: Prepared,
        now: Instant,
    ) -> Result<AiJobId, AiError> {
        if !self.registry.is_enabled() {
            return Err(AiError::Disabled);
        }
        if prepared.route.generation != self.registry.generation() {
            return Err(AiError::Stale(
                "the AI provider or model changed; prepare the request again".into(),
            ));
        }
        host.sharing_allowed()
            .map_err(|e| AiError::Denied(e.to_string()))?;
        if host.ai_scope().as_ref() != Some(&prepared.scope) {
            return Err(AiError::Stale(
                "the workspace or its permissions changed after the preview".into(),
            ));
        }
        let endpoint = prepared.route.endpoint.as_str().to_owned();
        // The click on Send is a grant for exactly this request.
        self.grants
            .grant(
                prepared.scope.clone(),
                prepared.route.route.clone(),
                &endpoint,
                prepared.operation,
                PathScope::Files(prepared.paths.clone()),
                now + Duration::from_secs(60),
                true,
            )
            .map_err(|e| AiError::Denied(e.to_string()))?;
        self.dispatch(prepared, now)
    }

    /// Send under an existing grant (scoped opt-ins such as automatic
    /// completion). Fails unless a matching grant exists.
    pub fn send_granted(
        &mut self,
        host: &dyn AiHost,
        prepared: Prepared,
        now: Instant,
    ) -> Result<AiJobId, AiError> {
        if !self.registry.is_enabled() {
            return Err(AiError::Disabled);
        }
        host.sharing_allowed()
            .map_err(|e| AiError::Denied(e.to_string()))?;
        if host.ai_scope().as_ref() != Some(&prepared.scope) {
            return Err(AiError::Stale(
                "the workspace or its permissions changed".into(),
            ));
        }
        self.dispatch(prepared, now)
    }

    /// Record a scoped grant the user chose (for example an automatic
    /// completion opt-in for one folder).
    #[allow(clippy::too_many_arguments)]
    pub fn grant(
        &mut self,
        scope: WorkspaceScope,
        route: &ResolvedRoute,
        operation: Operation,
        paths: PathScope,
        expires_at: Instant,
    ) -> Result<GrantId, Denied> {
        self.grants.grant(
            scope,
            route.route.clone(),
            route.endpoint.as_str(),
            operation,
            paths,
            expires_at,
            false,
        )
    }

    pub fn grants(&self) -> &Grants {
        &self.grants
    }

    fn dispatch(&mut self, prepared: Prepared, now: Instant) -> Result<AiJobId, AiError> {
        if prepared.route.generation != self.registry.generation() {
            return Err(AiError::Stale("the AI provider or model changed".into()));
        }
        let endpoint = prepared.route.endpoint.as_str().to_owned();
        let need = Need {
            scope: &prepared.scope,
            route: &prepared.route.route,
            endpoint: &endpoint,
            operation: prepared.operation,
            paths: &prepared.paths,
        };
        let grant = self
            .grants
            .take(&need, now)
            .map_err(|e| AiError::Denied(e.to_string()))?;
        let running_of_kind = |kind| {
            self.jobs
                .values()
                .filter(|r| r.kind == kind && r.job.is_some())
                .count()
        };
        let limit = match prepared.kind {
            JobKind::Interactive => self.limits.interactive,
            JobKind::Background => self.limits.background,
        };
        let start_now = running_of_kind(prepared.kind) < limit;
        if !start_now && self.queue.len() >= self.limits.max_queued {
            return Err(AiError::Busy);
        }
        let client = self.registry.client(&prepared.route)?;
        self.next_job += 1;
        let id = AiJobId(self.next_job);
        let bytes_sent = prepared.request.preview().len();
        self.push_audit(AuditRecord {
            job: id,
            at: now,
            operation: prepared.operation,
            route: prepared.route.route.to_string(),
            endpoint,
            bytes_sent,
            grant: Some(grant),
            outcome: if start_now {
                "sent".into()
            } else {
                "queued".into()
            },
        });
        let audit = self.audit_base + self.audit.len() - 1;
        let limits = AiLimits {
            max_queued_events: self.limits.max_queued_events,
            max_output_bytes: prepared.route.limits.max_output_bytes,
            max_retries: self.limits.max_retries,
            retry_backoff: self.limits.retry_backoff,
            ..AiLimits::default()
        };
        let mut running = Running {
            job: None,
            pending: Some((client, prepared.request, limits)),
            kind: prepared.kind,
            scope: prepared.scope,
            deadline: None,
            audit,
        };
        if start_now {
            self.start(&mut running, now);
        } else {
            self.queue.push_back(id);
        }
        self.jobs.insert(id, running);
        Ok(id)
    }

    fn start(&self, running: &mut Running, now: Instant) {
        if let Some((client, request, limits)) = running.pending.take() {
            let waker = Arc::clone(&self.waker);
            running.job = Some(AiJob::spawn_with_limits(
                client,
                &request,
                limits,
                move || waker(),
            ));
            running.deadline = Some(now + self.limits.total_deadline);
        }
    }

    /// Cancel one request. Its terminal event still arrives through
    /// [`poll`](Self::poll).
    pub fn cancel(&mut self, id: AiJobId) {
        if let Some(running) = self.jobs.get_mut(&id) {
            // The user's cancel decides the outcome, even if the deadline
            // passes before the job reports back.
            running.deadline = None;
            match &running.job {
                Some(job) => job.cancel(),
                None => running.pending = None,
            }
        }
    }

    fn cancel_all(&mut self) {
        let ids: Vec<_> = self.jobs.keys().copied().collect();
        for id in ids {
            self.cancel(id);
        }
    }

    /// Deliver events, after re-checking the host. Work whose workspace,
    /// epoch or sharing permission changed is cancelled and its output is
    /// not delivered.
    pub fn poll(&mut self, host: &dyn AiHost, now: Instant) -> Vec<(AiJobId, AiEvent)> {
        let scope = host.ai_scope();
        let sharing = host.sharing_allowed().is_ok();
        self.grants.retain_scope(scope.as_ref());
        let mut out = Vec::new();
        let mut finished = Vec::new();
        for (id, running) in &mut self.jobs {
            let allowed = sharing && scope.as_ref() == Some(&running.scope);
            if !allowed {
                if let Some(job) = running.job.take() {
                    job.cancel();
                }
                running.pending = None;
                out.push((*id, AiEvent::Cancelled));
                finished.push((*id, "cancelled: permission changed".to_owned()));
                continue;
            }
            if running.job.is_none() && running.pending.is_none() {
                out.push((*id, AiEvent::Cancelled));
                finished.push((*id, "cancelled before start".to_owned()));
                continue;
            }
            let Some(job) = &running.job else { continue };
            if running.deadline.is_some_and(|d| now >= d) {
                job.cancel();
                running.job = None;
                out.push((
                    *id,
                    AiEvent::Failed("the request took too long and was stopped".into()),
                ));
                finished.push((*id, "timed out".to_owned()));
                continue;
            }
            while let Some(event) = job.try_next() {
                let terminal = !matches!(event, AiEvent::Chunk(_));
                if terminal {
                    finished.push((*id, outcome_label(&event)));
                }
                out.push((*id, event));
                if terminal {
                    break;
                }
            }
        }
        for (id, outcome) in finished {
            if let Some(running) = self.jobs.remove(&id)
                && let Some(record) = running
                    .audit
                    .checked_sub(self.audit_base)
                    .and_then(|i| self.audit.get_mut(i))
            {
                record.outcome = outcome;
            }
            self.queue.retain(|q| *q != id);
        }
        self.start_queued(now);
        out
    }

    fn start_queued(&mut self, now: Instant) {
        let mut index = 0;
        while index < self.queue.len() {
            let id = self.queue[index];
            let Some(kind) = self.jobs.get(&id).map(|r| r.kind) else {
                self.queue.remove(index);
                continue;
            };
            let limit = match kind {
                JobKind::Interactive => self.limits.interactive,
                JobKind::Background => self.limits.background,
            };
            let running = self
                .jobs
                .values()
                .filter(|r| r.kind == kind && r.job.is_some())
                .count();
            if running < limit {
                self.queue.remove(index);
                let mut entry = self.jobs.remove(&id).expect("queued job exists");
                self.start(&mut entry, now);
                self.jobs.insert(id, entry);
            } else {
                index += 1;
            }
        }
    }

    /// When [`poll`](Self::poll) must run next for deadlines, if any job
    /// is running. Events themselves wake the host through the waker.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.jobs.values().filter_map(|r| r.deadline).min()
    }

    pub fn active_jobs(&self) -> usize {
        self.jobs.len()
    }

    pub fn audit(&self) -> impl Iterator<Item = &AuditRecord> {
        self.audit.iter()
    }

    fn push_audit(&mut self, record: AuditRecord) {
        if self.audit.len() >= self.limits.max_audit.max(1) {
            self.audit.pop_front();
            self.audit_base += 1;
        }
        self.audit.push_back(record);
    }
}

fn outcome_label(event: &AiEvent) -> String {
    match event {
        AiEvent::Finished => "finished".into(),
        AiEvent::Cancelled => "cancelled".into(),
        // Error text comes from the adapter, which scrubs secrets.
        AiEvent::Failed(message) => format!("failed: {message}"),
        AiEvent::Chunk(_) => "running".into(),
    }
}
