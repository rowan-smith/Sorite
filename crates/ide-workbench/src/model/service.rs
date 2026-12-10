//! The pattern every view uses for a workspace service call: request,
//! pending, result or error, cancel, timeout, and stale results dropped by
//! revision. Plus the connection state of a target as the status bar shows
//! it, and save state per document. Nothing here waits: the core answers
//! later (in `Ide::poll`), and the host feeds the answer in.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use ide_core::contracts::{ContractError, ExecutionTarget};
use ide_core::documents::DocumentId;
use ide_core::targets::TargetState;
use ide_core::{Ide, IdeEvent};

/// Default time a view waits before showing a request as timed out.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
/// A request pending this long marks its target degraded.
pub const SLOW: Duration = Duration::from_secs(1);

/// Identifies one request; a newer one supersedes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    generation: u64,
    /// The document revision the request was about, if any.
    revision: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Phase<T> {
    Idle,
    Pending { since: Instant, deadline: Instant },
    Ready(T),
    Failed(ContractError),
}

/// Counters that prove stale results are dropped, not shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RequestCounters {
    pub started: u64,
    pub stale: u64,
    pub timed_out: u64,
    pub cancelled: u64,
}

/// One view's request of one kind (a listing, a hover, a search).
#[derive(Debug, Clone)]
pub struct Request<T> {
    pub phase: Phase<T>,
    /// The last good result, kept on screen (marked) while a new request
    /// is pending or failed.
    pub last: Option<T>,
    generation: u64,
    current: Option<Ticket>,
    pub counters: RequestCounters,
}

impl<T> Default for Request<T> {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            last: None,
            generation: 0,
            current: None,
            counters: RequestCounters::default(),
        }
    }
}

impl<T: Clone> Request<T> {
    /// Start a request (superseding one in flight). `revision` is the
    /// document revision it is about.
    pub fn start(&mut self, now: Instant, timeout: Duration, revision: Option<u64>) -> Ticket {
        self.generation += 1;
        let ticket = Ticket {
            generation: self.generation,
            revision,
        };
        self.current = Some(ticket);
        self.phase = Phase::Pending {
            since: now,
            deadline: now + timeout,
        };
        self.counters.started += 1;
        ticket
    }

    /// An answer arrived. `revision_now` is the document's revision now:
    /// an answer about an older revision, or for a superseded or
    /// cancelled request, is dropped. Returns whether it was taken.
    pub fn finish(
        &mut self,
        ticket: Ticket,
        revision_now: Option<u64>,
        result: Result<T, ContractError>,
    ) -> bool {
        let current = self.current == Some(ticket);
        let fresh = ticket.revision.is_none() || ticket.revision == revision_now;
        if !current || !fresh {
            self.counters.stale += 1;
            if current {
                // About an older text: the view asks again.
                self.current = None;
                self.phase = Phase::Failed(ContractError::Stale);
            }
            return false;
        }
        self.current = None;
        self.phase = match result {
            Ok(value) => {
                self.last = Some(value.clone());
                Phase::Ready(value)
            }
            Err(error) => Phase::Failed(error),
        };
        true
    }

    pub fn cancel(&mut self) {
        if self.current.take().is_some() {
            self.counters.cancelled += 1;
            self.phase = Phase::Failed(ContractError::Cancelled);
        }
    }

    /// Time out a request past its deadline; true when it did.
    pub fn tick(&mut self, now: Instant) -> bool {
        if let Phase::Pending { deadline, .. } = self.phase
            && now >= deadline
        {
            self.current = None;
            self.counters.timed_out += 1;
            self.phase = Phase::Failed(ContractError::TimedOut);
            return true;
        }
        false
    }

    pub fn pending_for(&self, now: Instant) -> Option<Duration> {
        match self.phase {
            Phase::Pending { since, .. } => Some(now.saturating_duration_since(since)),
            _ => None,
        }
    }
}

/// A target's connection as the status bar shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    Connected,
    /// Connected, but replies are slow (a request has waited past
    /// [`SLOW`]).
    Degraded,
    Disconnected,
    /// Reconnected; views are pulling again.
    Resynchronising,
}

/// The connection of `target`, given the longest a request of it has been
/// pending.
pub fn connection(ide: &Ide, target: &ExecutionTarget, slowest: Option<Duration>) -> Connection {
    match ide.target_status(target).map(|s| s.state) {
        Some(TargetState::Disconnected) => Connection::Disconnected,
        Some(TargetState::Resynchronising) => Connection::Resynchronising,
        _ if slowest.is_some_and(|d| d >= SLOW) => Connection::Degraded,
        _ => Connection::Connected,
    }
}

/// A document's save as the tab and status bar show it. The core keeps
/// the buffer dirty until the written revision is confirmed; this only
/// says what is happening.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveState {
    Saving { since: Instant },
    Failed(String),
}

/// Save state of open documents (bounded by them: entries go when the
/// save ends well or the document closes).
#[derive(Debug, Default)]
pub struct Saves {
    states: BTreeMap<DocumentId, SaveState>,
}

impl Saves {
    /// Start a save; never waits.
    pub fn save(&mut self, ide: &mut Ide, doc: DocumentId, now: Instant) {
        match ide.save_async(doc) {
            Ok(()) => {
                self.states.insert(doc, SaveState::Saving { since: now });
            }
            Err(busy) => {
                self.states
                    .insert(doc, SaveState::Failed(format!("{busy:?}")));
            }
        }
    }

    /// Feed the core's events from `Ide::poll`.
    pub fn observe(&mut self, events: &[IdeEvent]) {
        for event in events {
            match event {
                IdeEvent::Saved(doc) => {
                    self.states.remove(doc);
                }
                IdeEvent::SaveFailed { id, error } => {
                    self.states
                        .insert(*id, SaveState::Failed(error.to_string()));
                }
                _ => {}
            }
        }
    }

    pub fn state(&self, doc: DocumentId) -> Option<&SaveState> {
        self.states.get(&doc)
    }

    /// Saving for longer than [`SLOW`]: the tab says so.
    pub fn slow(&self, doc: DocumentId, now: Instant) -> bool {
        matches!(self.states.get(&doc), Some(SaveState::Saving { since }) if now.saturating_duration_since(*since) >= SLOW)
    }

    pub fn forget(&mut self, doc: DocumentId) {
        self.states.remove(&doc);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_request_or_an_edit_makes_an_answer_stale() {
        let t0 = Instant::now();
        let mut r: Request<&str> = Request::default();
        let first = r.start(t0, DEFAULT_TIMEOUT, Some(1));
        let second = r.start(t0, DEFAULT_TIMEOUT, Some(1));
        assert!(!r.finish(first, Some(1), Ok("old")), "superseded");
        assert!(matches!(r.phase, Phase::Pending { .. }));
        assert!(
            !r.finish(second, Some(2), Ok("about rev 1")),
            "edited since"
        );
        assert_eq!(r.phase, Phase::Failed(ContractError::Stale));
        let third = r.start(t0, DEFAULT_TIMEOUT, Some(2));
        assert!(r.finish(third, Some(2), Ok("fresh")));
        assert_eq!(r.phase, Phase::Ready("fresh"));
        assert_eq!(r.counters.stale, 2);
    }

    #[test]
    fn requests_time_out_and_cancel_and_keep_the_last_result() {
        let t0 = Instant::now();
        let mut r: Request<u32> = Request::default();
        let a = r.start(t0, Duration::from_secs(2), None);
        assert!(r.finish(a, None, Ok(7)));
        let b = r.start(t0, Duration::from_secs(2), None);
        assert_eq!(r.pending_for(t0 + SLOW), Some(SLOW));
        assert!(!r.tick(t0 + Duration::from_secs(1)));
        assert!(r.tick(t0 + Duration::from_secs(2)));
        assert_eq!(r.phase, Phase::Failed(ContractError::TimedOut));
        assert!(!r.finish(b, None, Ok(8)), "after the timeout");
        assert_eq!(r.last, Some(7));
        r.start(t0, DEFAULT_TIMEOUT, None);
        r.cancel();
        r.cancel();
        assert_eq!(r.phase, Phase::Failed(ContractError::Cancelled));
        assert_eq!(
            (
                r.counters.timed_out,
                r.counters.cancelled,
                r.counters.started
            ),
            (1, 1, 3)
        );
    }
}
