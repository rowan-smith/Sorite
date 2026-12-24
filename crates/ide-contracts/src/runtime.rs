//! Process-local objects. None of these implements `Serialize` or
//! `Deserialize`: they hold shared state or a clock reading, or carry
//! authority that only the host may establish. Across a process boundary a
//! host sends [`crate::CancelRequest`] and [`crate::TimeBudget`] instead.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use crate::wire::{AgentSessionId, CallerRecord, ExtensionId, TimeBudget};

type Hook = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Inner {
    cancelled: AtomicBool,
    hooks: Mutex<Vec<Hook>>,
    /// Live children only: dead ones are pruned when a child is added.
    children: Mutex<Vec<Weak<Inner>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Inner {
    fn cancel(&self) {
        if self.cancelled.swap(true, Ordering::SeqCst) {
            return;
        }
        let hooks = std::mem::take(&mut *lock(&self.hooks));
        for hook in hooks {
            hook();
        }
        let children = std::mem::take(&mut *lock(&self.children));
        for child in children.iter().filter_map(Weak::upgrade) {
            child.cancel();
        }
    }
}

/// Cooperative cancellation shared between whoever asked for work and
/// whoever does it. Cloning shares the flag. Checking is one atomic load.
#[derive(Clone, Default)]
pub struct CancelToken(Arc<Inner>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// Cancel this token and its children, and run every hook once.
    pub fn cancel(&self) {
        self.0.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::SeqCst)
    }

    /// Run `hook` once on cancellation (at once if already cancelled); used
    /// to abort blocked I/O.
    pub fn on_cancel(&self, hook: impl FnOnce() + Send + 'static) {
        let mut hooks = lock(&self.0.hooks);
        if self.is_cancelled() {
            drop(hooks);
            hook();
        } else {
            hooks.push(Box::new(hook));
        }
    }

    /// A token cancelled with this one, which can also be cancelled on its
    /// own without affecting this one. The parent keeps only a weak link.
    pub fn child(&self) -> CancelToken {
        let child = CancelToken::new();
        let mut children = lock(&self.0.children);
        if self.is_cancelled() {
            drop(children);
            child.cancel();
            return child;
        }
        children.retain(|c| c.strong_count() > 0);
        children.push(Arc::downgrade(&child.0));
        child
    }

    /// Whether both handles share one flag.
    pub fn same_as(&self, other: &CancelToken) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for CancelToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("CancelToken")
            .field(&self.is_cancelled())
            .finish()
    }
}

/// A point on the monotonic clock after which work should stop, or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Deadline(Option<Instant>);

impl Deadline {
    /// No deadline.
    pub const NONE: Deadline = Deadline(None);

    pub fn at(instant: Instant) -> Self {
        Self(Some(instant))
    }

    /// `duration` from `now` (saturating far in the future).
    pub fn after(now: Instant, duration: Duration) -> Self {
        Self(now.checked_add(duration))
    }

    pub fn instant(&self) -> Option<Instant> {
        self.0
    }

    pub fn is_expired(&self, now: Instant) -> bool {
        self.0.is_some_and(|d| now >= d)
    }

    /// Time left, or `None` without a deadline.
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.0.map(|d| d.saturating_duration_since(now))
    }

    /// The earlier of two deadlines.
    pub fn min(self, other: Deadline) -> Deadline {
        match (self.0, other.0) {
            (Some(a), Some(b)) => Deadline(Some(a.min(b))),
            (a, b) => Deadline(a.or(b)),
        }
    }

    /// The wire form, measured from `now`.
    pub fn to_budget(&self, now: Instant) -> Option<TimeBudget> {
        self.remaining(now).map(TimeBudget::from_duration)
    }

    /// From the wire form, received at `now`.
    pub fn from_budget(budget: TimeBudget, now: Instant) -> Self {
        Self::after(now, budget.duration())
    }
}

/// One installation of an extension, as the platform host identified it
/// (ADR 0055, PF-013). Grants attach to this, never to the extension id a
/// manifest declares for itself: two packages declaring the same id are
/// two installations. Only the host constructs one, from its installation
/// records; nothing read from a manifest or request can (there is no
/// `Deserialize`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstallId {
    key: String,
    extension: ExtensionId,
}

impl InstallId {
    /// For the platform host only: `key` is the host's installation key
    /// (`builtin:<id>` for extensions compiled into Sorite).
    pub fn new(key: impl Into<String>, extension: ExtensionId) -> Self {
        Self {
            key: key.into(),
            extension,
        }
    }

    /// The host's installation key.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The extension id the installation declares (a display and
    /// addressing name).
    pub fn extension(&self) -> &ExtensionId {
        &self.extension
    }
}

impl std::fmt::Display for InstallId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.extension, self.key)
    }
}

/// Who a request is for. Set by the trusted host at the entry boundary,
/// never read from request data (there is no `Deserialize`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Caller {
    /// The person, through the frontend.
    User,
    /// A built-in feature, named for diagnostics.
    FirstParty(&'static str),
    /// An extension installation; the host builds it from its records.
    Extension(InstallId),
    Agent {
        run: u64,
        provider: String,
        model: String,
    },
}

impl Caller {
    /// The record shown to people (review, audit). Grants nothing.
    pub fn record(&self) -> CallerRecord {
        match self {
            Caller::User => CallerRecord::User,
            Caller::FirstParty(feature) => CallerRecord::FirstParty {
                feature: (*feature).to_owned(),
            },
            Caller::Extension(install) => CallerRecord::Extension {
                id: install.extension().clone(),
            },
            Caller::Agent {
                run,
                provider,
                model,
            } => CallerRecord::Agent {
                run: *run,
                provider: provider.clone(),
                model: model.clone(),
            },
        }
    }
}

/// One request as it travels through the core: who it is ultimately for,
/// who passed it on, and when to stop. Authority is the intersection over
/// the origin and every delegate; delegating can only narrow it.
#[derive(Debug, Clone)]
pub struct CallContext {
    origin: Caller,
    delegates: Vec<Caller>,
    cancel: CancelToken,
    deadline: Deadline,
    agent: Option<AgentBinding>,
    endpoint: Option<String>,
    /// The folders a state-changing call may affect (an agent run's
    /// ownership, AW-012). `None`: not limited beyond the access check.
    write_scope: Option<Arc<[std::path::PathBuf]>>,
}

/// The agent session a call is made in, and the session generation it was
/// issued under (ADR 0076). Set by the AI host from its own run records
/// when it builds the context; never read from request data or model
/// output. Kept through every delegation, so nested calls carry it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AgentBinding {
    pub session: AgentSessionId,
    pub generation: u64,
}

/// Longest delegation chain; deeper nesting is refused by the host.
pub const MAX_DELEGATES: usize = 8;

impl CallContext {
    /// For the host at an entry boundary.
    pub fn new(origin: Caller, cancel: CancelToken, deadline: Deadline) -> Self {
        Self {
            origin,
            delegates: Vec::new(),
            cancel,
            deadline,
            agent: None,
            endpoint: None,
            write_scope: None,
        }
    }

    /// For the AI host at its entry boundary: this call is made in an
    /// agent session, at `binding.generation`.
    pub fn in_agent_session(mut self, binding: AgentBinding) -> Self {
        self.agent = Some(binding);
        self
    }

    /// The agent session the call is made in, if any.
    pub fn agent_session(&self) -> Option<AgentBinding> {
        self.agent
    }

    /// For the AI host: the model endpoint the agent run's requests go to,
    /// checked against the session's charter on every call (ADR 0102 F7).
    pub fn with_route_endpoint(mut self, endpoint: &str) -> Self {
        self.endpoint = Some(endpoint.to_owned());
        self
    }

    /// For the AI host: state-changing calls may affect only these
    /// canonical folders (the run's ownership). Kept through delegation;
    /// nothing in request data sets it.
    pub fn with_write_scope(mut self, folders: Vec<std::path::PathBuf>) -> Self {
        self.write_scope = Some(folders.into());
        self
    }

    /// The folders state-changing calls are limited to, if any.
    pub fn write_scope(&self) -> Option<&[std::path::PathBuf]> {
        self.write_scope.as_deref()
    }

    /// The endpoint the host attached, if any.
    pub fn route_endpoint(&self) -> Option<&str> {
        self.endpoint.as_deref()
    }

    pub fn origin(&self) -> &Caller {
        &self.origin
    }

    pub fn delegates(&self) -> &[Caller] {
        &self.delegates
    }

    /// The origin, then each delegate in order.
    pub fn chain(&self) -> impl Iterator<Item = &Caller> {
        std::iter::once(&self.origin).chain(self.delegates.iter())
    }

    pub fn cancel(&self) -> &CancelToken {
        &self.cancel
    }

    pub fn deadline(&self) -> Deadline {
        self.deadline
    }

    /// Pass the request on through `via`. The new context keeps the origin
    /// and every earlier delegate, gets a child cancellation token, and
    /// keeps the earlier of the two deadlines. `None` when the chain is
    /// already [`MAX_DELEGATES`] long.
    pub fn delegate(&self, via: Caller, deadline: Deadline) -> Option<CallContext> {
        if self.delegates.len() >= MAX_DELEGATES {
            return None;
        }
        let mut delegates = self.delegates.clone();
        delegates.push(via);
        Some(CallContext {
            origin: self.origin.clone(),
            delegates,
            cancel: self.cancel.child(),
            deadline: self.deadline.min(deadline),
            agent: self.agent,
            endpoint: self.endpoint.clone(),
            write_scope: self.write_scope.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn cancellation_reaches_children_once_and_not_parents() {
        let parent = CancelToken::new();
        let child = parent.child();
        let grandchild = child.child();
        let runs = Arc::new(AtomicUsize::new(0));
        let r = Arc::clone(&runs);
        grandchild.on_cancel(move || {
            r.fetch_add(1, Ordering::SeqCst);
        });
        let sibling = parent.child();
        sibling.cancel();
        assert!(!parent.is_cancelled(), "a child does not cancel its parent");
        assert!(!child.is_cancelled());
        parent.cancel();
        parent.cancel();
        assert!(child.is_cancelled() && grandchild.is_cancelled());
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert!(
            parent.child().is_cancelled(),
            "a child of a cancelled token starts cancelled"
        );
        let late = Arc::new(AtomicUsize::new(0));
        let l = Arc::clone(&late);
        parent.on_cancel(move || {
            l.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(late.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn dropped_children_are_not_kept() {
        let parent = CancelToken::new();
        for _ in 0..1000 {
            drop(parent.child());
        }
        let _live = parent.child();
        assert!(lock(&parent.0.children).len() <= 2);
    }

    #[test]
    fn deadlines_and_their_wire_form() {
        let now = Instant::now();
        let d = Deadline::after(now, Duration::from_millis(250));
        assert!(!d.is_expired(now));
        assert!(d.is_expired(now + Duration::from_millis(250)));
        assert_eq!(d.to_budget(now), Some(TimeBudget { millis: 250 }));
        assert_eq!(Deadline::from_budget(TimeBudget { millis: 250 }, now), d);
        assert_eq!(Deadline::NONE.to_budget(now), None);
        assert_eq!(d.min(Deadline::NONE), d);
        assert!(!Deadline::NONE.is_expired(now));
    }

    #[test]
    fn delegation_narrows_and_is_bounded() {
        let ctx = CallContext::new(Caller::User, CancelToken::new(), Deadline::NONE);
        let now = Instant::now();
        let ext = InstallId::new("test", ExtensionId::parse("acme.tools").unwrap());
        let d = ctx
            .delegate(
                Caller::Extension(ext.clone()),
                Deadline::after(now, Duration::from_secs(1)),
            )
            .unwrap();
        assert_eq!(d.origin(), &Caller::User);
        assert_eq!(d.delegates(), &[Caller::Extension(ext)]);
        assert!(d.deadline().instant().is_some());
        ctx.cancel().cancel();
        assert!(
            d.cancel().is_cancelled(),
            "cancelling the request cancels its delegates"
        );
        let mut deep = ctx.clone();
        for _ in 0..MAX_DELEGATES {
            deep = deep
                .delegate(Caller::FirstParty("test"), Deadline::NONE)
                .unwrap();
        }
        assert!(
            deep.delegate(Caller::FirstParty("test"), Deadline::NONE)
                .is_none()
        );
        assert_eq!(deep.chain().count(), MAX_DELEGATES + 1);
    }
}
