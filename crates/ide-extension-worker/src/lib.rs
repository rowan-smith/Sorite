//! Extensions with code of their own, from Sorite's side (EM-016B,
//! ADR 0116): one process for each extension that is used, started by the
//! first call and ended when nobody has asked for a while.
//!
//! [`Extension`] is what an owner holds. Asking never waits: calls go to a
//! thread of the extension's own, and what comes back is an [`Event`] to
//! take when there is time. What an extension asks of Sorite is an event
//! too ([`Question`]): this crate decides nothing about permissions.
//!
//! An extension is not trusted. Every length, count and duration has a
//! limit, and an extension that breaks one is ended with its process,
//! because it cannot be relied on to stop. Its next call starts a new one,
//! as often as the service policy allows.

mod link;
mod slots;
mod worker;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use ide_contracts::runtime::CancelToken;
use ide_extension_channel::{Answer, Ask, Version};
use ide_process::Supervisor;
use ide_process::supervision::ServicePolicy;
use serde_json::Value;

pub use slots::Slots;

/// Calls waiting for one extension; more are refused.
pub const MAX_WAITING: usize = 16;
/// Text an extension leaves about itself; older lines go.
pub const MAX_RECORD: usize = 64 * 1024;

/// Why there is no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The extension's own error. It goes on.
    Failed(String),
    TimedOut,
    Cancelled,
    /// It ended by itself.
    Ended(String),
    /// It did something that cannot be continued: its own last words.
    Fault(String),
    /// It said something that is not the protocol.
    Protocol(String),
    /// More than it may have.
    Limit(Limit),
    /// Too many calls are waiting, or too many extensions run.
    Busy,
    /// Its file or the program that runs it cannot be used.
    NotStarted(String),
    /// Its file is no extension; why can name things from that file.
    Refused(String),
    /// It is built for another version of the interface.
    Version {
        wants: Version,
    },
    /// It failed too often, or could not be started, and stays off until
    /// it is turned off and on again. The reason is the last failure's.
    Off(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    Memory,
    /// Requests to Sorite during one call.
    Requests,
    Processor,
    /// Text about its faults.
    Faults,
}

/// Longest text of a failure.
const MAX_WHY: usize = 4 * 1024;

/// Text from outside, to be shown: nothing in it may act on what shows it,
/// or make it read in another order than it is written.
pub fn plain(text: &str) -> String {
    let end = text.floor_char_boundary(text.len().min(MAX_WHY));
    let shown = text[..end].chars().map(|c| match c {
        '\n' | '\t' => c,
        '\u{61c}' | '\u{200e}' | '\u{200f}' => ' ',
        '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{e0000}'..='\u{e007f}' => ' ',
        c if c.is_control() => ' ',
        c => c,
    });
    let mut shown: String = shown.collect();
    if end < text.len() {
        shown.push('…');
    }
    shown
}

impl Failure {
    /// The same, with its text made [`plain`].
    fn plain(self) -> Self {
        match self {
            Self::Failed(why) => Self::Failed(plain(&why)),
            Self::Ended(why) => Self::Ended(plain(&why)),
            Self::Protocol(why) => Self::Protocol(plain(&why)),
            Self::NotStarted(why) => Self::NotStarted(plain(&why)),
            Self::Off(why) => Self::Off(plain(&why)),
            Self::Fault(words) => Self::Fault(plain(&words)),
            Self::Refused(words) => Self::Refused(plain(&words)),
            other => other,
        }
    }

    /// What the extension or its file says, which [`Display`](std::fmt::Display)
    /// leaves out: to be shown as theirs, never as Sorite's.
    pub fn words(&self) -> Option<&str> {
        match self {
            Self::Failed(words) | Self::Fault(words) | Self::Refused(words) => Some(words),
            _ => None,
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Failed(_) => f.write_str("the extension answered with an error"),
            Failure::Fault(_) => f.write_str("the extension ended with a fault"),
            Failure::Refused(_) => f.write_str("its file is no extension that Sorite can run"),
            Failure::TimedOut => f.write_str("it took too long"),
            Failure::Cancelled => f.write_str("it was cancelled"),
            Failure::Ended(why) => write!(f, "the extension ended: {why}"),
            Failure::Protocol(why) => write!(f, "the extension sent a wrong message: {why}"),
            Failure::Limit(Limit::Memory) => f.write_str("the extension used too much memory"),
            Failure::Limit(Limit::Requests) => {
                f.write_str("the extension asked Sorite for too much in one call")
            }
            Failure::Limit(Limit::Processor) => {
                f.write_str("the extension used too much processor time")
            }
            Failure::Limit(Limit::Faults) => {
                f.write_str("the extension reported faults without an end")
            }
            Failure::Busy => f.write_str("too much is waiting; try again later"),
            Failure::NotStarted(why) => write!(f, "the extension could not be started: {why}"),
            Failure::Version { wants } => write!(
                f,
                "the extension is built for version {wants} of the extension interface; this Sorite has {}",
                ide_extension_channel::INTERFACE
            ),
            Failure::Off(why) => write!(
                f,
                "the extension stays off until you turn it on again: {why}"
            ),
        }
    }
}

/// What a process uses, as the platform reports it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub memory: Option<u64>,
    pub cpu: Option<Duration>,
}

/// Reads [`Usage`] of a process that is still this program's child.
pub type Meter = Arc<dyn Fn(u32) -> Usage + Send + Sync>;

/// What an extension may use (the extension runtime plan, "Limits").
#[derive(Debug, Clone)]
pub struct Limits {
    /// Memory of the extension itself.
    pub memory: u64,
    /// What the process around it may use beside that.
    pub around: u64,
    /// Until it has said which version it is built for.
    pub start: Duration,
    /// Longest call.
    pub call: Duration,
    /// Requests to Sorite during one call.
    pub requests: u32,
    /// Processor time in any [`Limits::window`].
    pub processor: Duration,
    pub window: Duration,
    /// Ended after this long without a call.
    pub idle: Duration,
    /// How often it may be started again.
    pub policy: ServicePolicy,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory: 128 * 1024 * 1024,
            around: 64 * 1024 * 1024,
            start: Duration::from_secs(10),
            call: Duration::from_secs(5),
            requests: 1_000,
            processor: Duration::from_secs(10),
            window: Duration::from_secs(60),
            idle: Duration::from_secs(30),
            policy: ServicePolicy::LANGUAGE_SERVER,
        }
    }
}

/// Everything needed to start one extension.
#[derive(Clone)]
pub struct Start {
    /// Names it in the list of processes.
    pub id: String,
    pub supervisor: Supervisor,
    /// The program that runs extensions.
    pub program: PathBuf,
    /// The extension's file, and the SHA-256 it was installed with.
    pub module: PathBuf,
    pub digest: [u8; 32],
    pub limits: Limits,
    /// May it run where the system does not hold the program as well
    /// (Windows and macOS so far, EM-016C)? Only for extensions this
    /// project wrote. On Linux nothing runs without that.
    pub unheld: bool,
    pub meter: Meter,
    /// Shared by all extensions of this Sorite.
    pub slots: Slots,
    /// Called when there is an event to take.
    pub wake: Arc<dyn Fn() + Send + Sync>,
}

impl std::fmt::Debug for Start {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Start")
            .field("id", &self.id)
            .field("program", &self.program)
            .field("module", &self.module)
            .finish_non_exhaustive()
    }
}

/// Names a call of one [`Extension`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Ticket(pub u64);

/// Something for the owner.
#[derive(Debug)]
pub enum Event {
    Done {
        ticket: Ticket,
        result: Result<Answer, Failure>,
    },
    Asked(Question),
}

/// What an extension asks during a call. Dropped unanswered, it is refused.
#[derive(Debug)]
pub struct Question {
    /// The call it belongs to.
    pub ticket: Ticket,
    pub ask: Ask,
    /// Cancelled when nobody waits for the answer any more.
    pub cancel: CancelToken,
    reply: SyncSender<Result<String, String>>,
}

impl Question {
    pub fn answer(self, result: Result<String, String>) {
        // Nobody waits any more: the call is over.
        let _ = self.reply.try_send(result);
    }
}

/// How an extension is, for the person.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// Its process, while there is one.
    pub process: Option<u32>,
    pub starts: u64,
    pub calls: u64,
    pub last_failure: Option<Failure>,
    /// Why it is not started again until it is turned off and on.
    pub off: Option<String>,
}

/// A line of an extension's record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    /// Sorite says it. Everything else is the extension's own words.
    pub from_sorite: bool,
}

#[derive(Debug, Default)]
struct Shared {
    status: Status,
    record: Vec<Line>,
    record_bytes: usize,
}

impl Shared {
    fn note(&mut self, line: &str, from_sorite: bool) {
        let text = plain(line).replace('\n', " ");
        self.record_bytes += text.len() + 1;
        self.record.push(Line { text, from_sorite });
        let mut gone = 0;
        while self.record_bytes > MAX_RECORD {
            self.record_bytes -= self.record[gone].text.len() + 1;
            gone += 1;
        }
        self.record.drain(..gone);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct Job {
    ticket: Ticket,
    name: String,
    input: Value,
    deadline: Duration,
    cancel: CancelToken,
}

/// An extension that is turned on. Holding one costs nothing: its thread
/// and its process start with the first call.
#[derive(Debug)]
pub struct Extension {
    start: Arc<Start>,
    shared: Arc<Mutex<Shared>>,
    active: Option<Active>,
    next: u64,
}

#[derive(Debug)]
struct Active {
    jobs: SyncSender<Job>,
    events: Receiver<Event>,
    /// Everything of this activation ends with it.
    on: CancelToken,
    thread: std::thread::JoinHandle<()>,
}

impl Extension {
    pub fn new(start: Start) -> Self {
        Self {
            start: Arc::new(start),
            shared: Arc::default(),
            active: None,
            next: 0,
        }
    }

    /// Ask, without waiting. A longer `deadline` than the limit is the
    /// limit.
    pub fn ask(
        &mut self,
        name: &str,
        input: Value,
        deadline: Duration,
        cancel: &CancelToken,
    ) -> Result<Ticket, Failure> {
        if self.active.is_none() {
            self.active = Some(self.activate()?);
        }
        let ticket = Ticket(self.next + 1);
        let job = Job {
            ticket,
            name: name.to_owned(),
            input,
            deadline: deadline.min(self.start.limits.call),
            cancel: cancel.clone(),
        };
        let active = self.active.as_ref().expect("active");
        match active.jobs.try_send(job) {
            Ok(()) => {
                self.next += 1;
                lock(&self.shared).status.calls += 1;
                Ok(ticket)
            }
            Err(TrySendError::Full(_)) => Err(Failure::Busy),
            Err(TrySendError::Disconnected(_)) => {
                Err(Failure::NotStarted("its thread ended".into()))
            }
        }
    }

    /// What happened, oldest first.
    pub fn next_event(&self) -> Option<Event> {
        self.active.as_ref()?.events.try_recv().ok()
    }

    /// Wait for what happens next (tests; an owner's thread never does).
    pub fn wait_event(&self, most: Duration) -> Option<Event> {
        self.active.as_ref()?.events.recv_timeout(most).ok()
    }

    /// End everything it has and drop what is on its way. Returns at once;
    /// the thread of the extension ends the process. A later call starts
    /// anew.
    pub fn turn_off(&mut self) {
        if let Some(active) = self.active.take() {
            active.on.cancel();
        }
    }

    /// [`Self::turn_off`], and wait until it is gone.
    pub fn turn_off_and_wait(&mut self) {
        if let Some(active) = self.active.take() {
            active.on.cancel();
            // Its thread may be waiting to hand something over.
            drop(active.events);
            drop(active.jobs);
            let _ = active.thread.join();
        }
    }

    /// Whether nothing of it is left after [`Self::turn_off`]: its thread
    /// ends last, after the process.
    pub fn is_gone(&self) -> bool {
        self.active.is_none() && Arc::strong_count(&self.start) == 1
    }

    pub fn status(&self) -> Status {
        lock(&self.shared).status.clone()
    }

    /// What it noted and what it said about its faults, oldest first.
    pub fn record(&self) -> Vec<Line> {
        lock(&self.shared).record.clone()
    }

    fn activate(&self) -> Result<Active, Failure> {
        let (jobs, todo) = sync_channel(MAX_WAITING);
        // Room for every answer and one unread question of each call.
        let (tx, events) = sync_channel(2 * (MAX_WAITING + 1));
        let on = CancelToken::new();
        let worker = worker::Worker::new(
            Arc::clone(&self.start),
            Arc::clone(&self.shared),
            tx,
            on.clone(),
        );
        let thread = std::thread::Builder::new()
            .name("extension".into())
            .spawn(move || worker.run(&todo))
            .map_err(|e| Failure::NotStarted(e.to_string()))?;
        Ok(Active {
            jobs,
            events,
            on,
            thread,
        })
    }
}

impl Drop for Extension {
    fn drop(&mut self) {
        self.turn_off();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_keeps_the_latest_and_nothing_that_acts() {
        let mut shared = Shared::default();
        shared.note("a\u{1b}[2Jb\nc\u{202e}d", false);
        assert_eq!(shared.record[0].text, "a [2Jb c d");
        assert!(!shared.record[0].from_sorite);
        for i in 0..100 {
            shared.note(&format!("{i}{}", "ä".repeat(3000)), false);
        }
        assert!(shared.record_bytes <= MAX_RECORD);
        assert_eq!(
            shared.record_bytes,
            shared
                .record
                .iter()
                .map(|l| l.text.len() + 1)
                .sum::<usize>()
        );
        assert!(shared.record.last().unwrap().text.starts_with("99"));
        assert!(shared.record.iter().all(|l| l.text.len() <= MAX_WHY + 3));
    }
}
