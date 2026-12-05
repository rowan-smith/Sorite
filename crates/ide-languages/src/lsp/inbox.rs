//! Inbound side of one language-server connection.
//!
//! The reader thread reserves memory for a message *before* reading its
//! body, from two budgets: one per connection and one shared by every
//! connection of the application. The reservation travels with the decoded
//! event and is released when the event is dropped, whichever way that
//! happens (handled by the manager, discarded as stale, refused because the
//! connection was cancelled, or left over at disconnect).
//!
//! Ordering guarantee: an event is in the queue before the waker is called,
//! so a wakeup can never be "used up" before the event it announces is
//! visible.
//!
//! Terminal states (connection closed, process failed to start) bypass the
//! queue in a separate slot, so they stay observable when the queue is full.
//!
//! Waiting for room is cancellable: [`Inbox::cancel`] wakes every waiter,
//! and a cancelled inbox accepts nothing more.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use super::client::TransportEvent;

/// Fixed per-event cost (queue node, routing data), in bytes.
pub const EVENT_OVERHEAD_BYTES: usize = 512;
/// Decoded JSON costs more than its text; this multiplier is a conservative
/// estimate for typical LSP payloads (objects with string fields). Payloads
/// made of many tiny elements can exceed it; the frame size limit still
/// bounds them.
pub const DECODE_FACTOR: usize = 3;

/// Bytes reserved for a message whose body is `body` bytes long.
pub fn message_cost(body: usize) -> usize {
    body.saturating_mul(DECODE_FACTOR)
        .saturating_add(EVENT_OVERHEAD_BYTES)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// Memory shared by every connection of the application.
#[derive(Debug)]
pub struct InboundBudget {
    used: Mutex<usize>,
    released: Condvar,
    max: usize,
}

impl InboundBudget {
    pub fn new(max: usize) -> Arc<Self> {
        Arc::new(Self {
            used: Mutex::new(0),
            released: Condvar::new(),
            max,
        })
    }

    /// Bytes currently reserved by all connections.
    pub fn used(&self) -> usize {
        *lock(&self.used)
    }

    pub fn max(&self) -> usize {
        self.max
    }
}

/// How a connection ended; delivered outside the event queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Terminal {
    /// stdout closed: the server exited or crashed, or sent something that
    /// broke the protocol (`error`).
    Closed {
        status: Option<String>,
        error: Option<String>,
    },
    /// The process could not be started; not retried automatically.
    StartFailed { message: String },
}

/// Why a reservation was not made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The connection was cancelled while waiting.
    Cancelled,
    /// One message would exceed a whole budget: it can never fit.
    TooLarge { cost: usize, limit: usize },
}

#[derive(Default)]
struct State {
    events: VecDeque<(TransportEvent, Reservation)>,
    reserved: usize,
    terminal: Option<Terminal>,
}

pub struct Inbox {
    state: Mutex<State>,
    room: Condvar,
    cancelled: AtomicBool,
    max_events: usize,
    max_bytes: usize,
    app: Arc<InboundBudget>,
    waker: Arc<dyn Fn() + Send + Sync>,
}

impl std::fmt::Debug for Inbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inbox")
            .field("reserved", &self.reserved())
            .field("cancelled", &self.is_cancelled())
            .finish_non_exhaustive()
    }
}

/// Memory held for one inbound message; released on drop.
pub struct Reservation {
    inbox: Arc<Inbox>,
    bytes: usize,
}

impl std::fmt::Debug for Reservation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reservation")
            .field("bytes", &self.bytes)
            .finish()
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        {
            let mut state = lock(&self.inbox.state);
            state.reserved -= self.bytes;
        }
        self.inbox.room.notify_all();
        let app = &self.inbox.app;
        *lock(&app.used) -= self.bytes;
        app.released.notify_all();
    }
}

impl Inbox {
    pub fn new(
        max_events: usize,
        max_bytes: usize,
        app: Arc<InboundBudget>,
        waker: Arc<dyn Fn() + Send + Sync>,
    ) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::default(),
            room: Condvar::new(),
            cancelled: AtomicBool::new(false),
            max_events: max_events.max(1),
            max_bytes,
            app,
            waker,
        })
    }

    /// Reserve `cost` bytes from both budgets, waiting for room. Order is
    /// fixed (shared budget first) and no lock is held while waiting on the
    /// other, so two connections cannot deadlock.
    pub fn reserve(self: &Arc<Self>, cost: usize) -> Result<Reservation, Refused> {
        if self.is_cancelled() {
            return Err(Refused::Cancelled);
        }
        let limit = self.max_bytes.min(self.app.max);
        if cost > limit {
            return Err(Refused::TooLarge { cost, limit });
        }
        {
            let mut used = lock(&self.app.used);
            while *used + cost > self.app.max {
                if self.is_cancelled() {
                    return Err(Refused::Cancelled);
                }
                used = self
                    .app
                    .released
                    .wait(used)
                    .unwrap_or_else(|p| p.into_inner());
            }
            *used += cost;
        }
        let mut state = lock(&self.state);
        while state.reserved + cost > self.max_bytes {
            if self.is_cancelled() {
                drop(state);
                self.release_app(cost);
                return Err(Refused::Cancelled);
            }
            state = self.room.wait(state).unwrap_or_else(|p| p.into_inner());
        }
        if self.is_cancelled() {
            drop(state);
            self.release_app(cost);
            return Err(Refused::Cancelled);
        }
        state.reserved += cost;
        Ok(Reservation {
            inbox: Arc::clone(self),
            bytes: cost,
        })
    }

    fn release_app(&self, cost: usize) {
        *lock(&self.app.used) -= cost;
        self.app.released.notify_all();
    }

    /// Queue an event, waiting while the queue is full, then wake the
    /// consumer. Returns `false` (dropping the event and its reservation)
    /// if the inbox was cancelled.
    pub fn publish(&self, event: TransportEvent, reservation: Reservation) -> bool {
        let mut state = lock(&self.state);
        while state.events.len() >= self.max_events && !self.is_cancelled() {
            state = self.room.wait(state).unwrap_or_else(|p| p.into_inner());
        }
        if self.is_cancelled() {
            drop(state);
            drop(reservation);
            return false;
        }
        state.events.push_back((event, reservation));
        drop(state);
        // After publication: the consumer that wakes will see the event.
        (self.waker)();
        true
    }

    /// Next event, if any; frees queue room. Drop the reservation once the
    /// event has been handled.
    pub fn pop(&self) -> Option<(TransportEvent, Reservation)> {
        let next = lock(&self.state).events.pop_front();
        if next.is_some() {
            self.room.notify_all();
        }
        next
    }

    pub fn is_empty(&self) -> bool {
        lock(&self.state).events.is_empty()
    }

    /// Record how the connection ended and wake the consumer. Never waits for queue room.
    pub fn set_terminal(&self, terminal: Terminal) {
        if self.is_cancelled() {
            return; // already retired: the outcome was handled
        }
        {
            let mut state = lock(&self.state);
            // First report wins, except that a protocol error found by the
            // reader explains more than a bare exit seen by the supervisor.
            let replace = matches!(
                (&state.terminal, &terminal),
                (None, _)
                    | (
                        Some(Terminal::Closed { error: None, .. }),
                        Terminal::Closed { error: Some(_), .. },
                    )
            );
            if replace {
                state.terminal = Some(terminal);
            }
        }
        (self.waker)();
    }

    /// The connection's end, once. A cancelled (retired) inbox reports none.
    pub fn take_terminal(&self) -> Option<Terminal> {
        if self.is_cancelled() {
            return None;
        }
        lock(&self.state).terminal.take()
    }

    pub fn has_terminal(&self) -> bool {
        lock(&self.state).terminal.is_some()
    }

    /// Stop accepting events, discard queued ones (releasing their memory)
    /// and wake every waiting reader. Idempotent.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let discarded = std::mem::take(&mut lock(&self.state).events);
        self.room.notify_all();
        // Take the shared lock so a reader between its check and its wait
        // cannot miss this notification.
        drop(lock(&self.app.used));
        self.app.released.notify_all();
        drop(discarded); // releases outside every lock
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Bytes reserved by this connection (queued or being read).
    pub fn reserved(&self) -> usize {
        lock(&self.state).reserved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use lsp_server::Notification;

    fn note() -> TransportEvent {
        TransportEvent::Notification(Notification::new("x".into(), serde_json::Value::Null))
    }

    fn inbox(events: usize, bytes: usize, app: &Arc<InboundBudget>) -> Arc<Inbox> {
        Inbox::new(events, bytes, Arc::clone(app), Arc::new(|| {}))
    }

    #[test]
    fn the_wakeup_follows_publication() {
        // Deterministic: the waker itself checks that the event is visible.
        let app = InboundBudget::new(1 << 20);
        let seen = Arc::new(AtomicUsize::new(0));
        let slot: Arc<Mutex<Option<Arc<Inbox>>>> = Arc::default();
        let waker = {
            let (seen, slot) = (Arc::clone(&seen), Arc::clone(&slot));
            Arc::new(move || {
                let inbox = lock(&slot).clone().expect("set");
                assert!(!inbox.is_empty(), "woken before the event was queued");
                seen.fetch_add(1, Ordering::SeqCst);
            })
        };
        let inbox = Inbox::new(4, 1 << 20, app, waker);
        *lock(&slot) = Some(Arc::clone(&inbox));
        for _ in 0..3 {
            let reservation = inbox.reserve(100).unwrap();
            assert!(inbox.publish(note(), reservation));
        }
        assert_eq!(seen.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn a_shared_budget_is_exhausted_across_connections_and_released_on_drop() {
        let app = InboundBudget::new(1000);
        let a = inbox(10, 800, &app);
        let b = inbox(10, 800, &app);
        let held = a.reserve(600).unwrap();
        assert!(b.publish(note(), b.reserve(300).unwrap()));
        assert_eq!(app.used(), 900);

        // `a` cannot get 200 more until `b`'s event is consumed.
        let (tx, rx) = mpsc::channel();
        let waiter = {
            let a = Arc::clone(&a);
            thread::spawn(move || {
                let r = a.reserve(200);
                tx.send(()).unwrap();
                r.map(|r| r.bytes)
            })
        };
        assert!(
            rx.recv_timeout(Duration::from_millis(100)).is_err(),
            "blocked"
        );
        let (_, reservation) = b.pop().unwrap();
        drop(reservation);
        rx.recv_timeout(Duration::from_secs(5)).expect("released");
        assert_eq!(waiter.join().unwrap(), Ok(200));
        drop(held);
        assert_eq!(app.used(), 0, "every reservation released");
        assert_eq!(a.reserved() + b.reserved(), 0);
    }

    #[test]
    fn cancel_releases_queued_events_and_wakes_blocked_readers() {
        let app = InboundBudget::new(10_000);
        let conn = inbox(1, 300, &app);
        assert!(conn.publish(note(), conn.reserve(200).unwrap()));
        // One reader waits for bytes, another for queue room.
        let bytes_waiter = {
            let conn = Arc::clone(&conn);
            thread::spawn(move || conn.reserve(200).map(|_| ()))
        };
        let room_waiter = {
            let conn = Arc::clone(&conn);
            thread::spawn(move || {
                // Fits the byte budget only after cancel; publish must not hang.
                let r = conn.reserve(50).unwrap();
                conn.publish(note(), r)
            })
        };
        thread::sleep(Duration::from_millis(50));
        conn.cancel();
        assert_eq!(bytes_waiter.join().unwrap(), Err(Refused::Cancelled));
        assert!(!room_waiter.join().unwrap());
        assert!(conn.pop().is_none());
        assert_eq!(app.used(), 0);
        assert_eq!(conn.reserved(), 0);
        assert_eq!(conn.reserve(1).unwrap_err(), Refused::Cancelled);
    }

    #[test]
    fn terminal_state_is_visible_while_the_queue_is_full() {
        let app = InboundBudget::new(10_000);
        let conn = inbox(1, 10_000, &app);
        assert!(conn.publish(note(), conn.reserve(10).unwrap()));
        let blocked = {
            let conn = Arc::clone(&conn);
            thread::spawn(move || {
                let r = conn.reserve(10).unwrap();
                conn.publish(note(), r)
            })
        };
        thread::sleep(Duration::from_millis(50));
        conn.set_terminal(Terminal::Closed {
            status: None,
            error: Some("boom".into()),
        });
        assert!(conn.has_terminal(), "observable without draining the queue");
        conn.cancel();
        // Retired: later reports are ignored, so it is handled only once.
        conn.set_terminal(Terminal::Closed {
            status: None,
            error: None,
        });
        assert_eq!(conn.take_terminal(), None);
        assert!(!blocked.join().unwrap());
        assert_eq!(app.used(), 0);
    }

    #[test]
    fn a_message_larger_than_a_budget_is_refused_not_waited_for() {
        let app = InboundBudget::new(1000);
        let conn = inbox(4, 500, &app);
        assert_eq!(
            conn.reserve(600).unwrap_err(),
            Refused::TooLarge {
                cost: 600,
                limit: 500
            }
        );
    }
}
