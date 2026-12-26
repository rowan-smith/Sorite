//! One way to run an extension, over different carriers (P4-036): the
//! same program as a supervised process, as a WebAssembly component in
//! this process, or as a component in a process of its own.
//!
//! Everything a caller can rely on is here and not in a carrier: bounded
//! messages, a deadline and a cancellation for each call, host calls
//! checked against what the person granted, and answers of an earlier
//! activation dropped. A carrier only starts something that reads and
//! writes bytes, says how much memory it uses, and ends it.

#[cfg(feature = "interpreter")]
pub mod interpreter;
pub mod process;
#[cfg(feature = "wasm")]
pub mod wasm;

use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ert_contract::{Answer, CONTRACT, Call, FromExtension, MAX_ITEMS, MAX_MESSAGE, ToExtension};
use ide_contracts::runtime::CancelToken;
use ide_process::framing::{FrameLimits, encode_frame, read_frame};

/// Calls waiting for one extension; more are refused.
pub const MAX_WAITING: usize = 16;
/// Host calls one call may make; more end the extension.
pub const MAX_HOST_CALLS: u32 = 1_000;
/// Messages read ahead of what the host has looked at.
const READ_AHEAD: usize = 8;
/// Messages written ahead of what the extension has read.
const WRITE_AHEAD: usize = 2;
/// How often a running call's memory is looked at.
const LOOK: Duration = Duration::from_millis(20);
/// Starts allowed in [`START_WINDOW`] before an extension stays off.
pub const MAX_STARTS: usize = 3;
const START_WINDOW: Duration = Duration::from_secs(60);

/// Why there is no answer. Data, never a panic of the host (ADR 0051).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The extension's own error.
    Failed(String),
    TimedOut,
    Cancelled,
    /// It ended by itself.
    Crashed(String),
    /// It said something that is not the protocol.
    Protocol(String),
    /// More memory or host calls than it may have.
    Limit(&'static str),
    /// The queue is full.
    Busy,
    /// It failed too often and stays off.
    Off,
    Incompatible {
        wants: (u16, u16),
    },
}

/// A started extension.
pub trait Running: Send {
    /// Its two ends; taken once.
    fn link(&mut self) -> (Box<dyn Write + Send>, Box<dyn Read + Send>);
    /// Bytes it uses now, or `None` when the carrier limits it itself.
    fn memory(&mut self) -> Option<u64>;
    /// End it, whatever it is doing.
    fn stop(&mut self);
    /// Why it ended, for the person.
    fn ending(&mut self) -> String;
}

pub trait Carrier: Send {
    fn start(&mut self) -> Result<Box<dyn Running>, String>;
}

/// What the person allowed: files, by folder.
#[derive(Debug, Clone, Default)]
pub struct Grants {
    pub read: Vec<PathBuf>,
}

impl Grants {
    /// The only host call. Links are followed before the check, so a link
    /// cannot lead out of what was granted.
    fn read_text(&self, path: &str) -> Result<String, String> {
        const REFUSED: &str = "not allowed";
        let base = self.read.first().ok_or(REFUSED)?;
        let real = std::fs::canonicalize(base.join(path)).map_err(|_| REFUSED)?;
        if !self
            .read
            .iter()
            .filter_map(|g| std::fs::canonicalize(g).ok())
            .any(|g| real.starts_with(g))
        {
            return Err(REFUSED.into());
        }
        let file = std::fs::File::open(&real).map_err(|_| REFUSED)?;
        if !file.metadata().is_ok_and(|m| m.is_file()) {
            return Err(REFUSED.into());
        }
        let mut text = String::new();
        file.take(MAX_MESSAGE as u64 / 2 + 1)
            .read_to_string(&mut text)
            .map_err(|_| "not text")?;
        if text.len() > MAX_MESSAGE / 2 {
            return Err("too large".into());
        }
        Ok(text)
    }
}

#[derive(Debug, Clone)]
pub struct Limits {
    pub memory: u64,
    pub start: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory: 128 * 1024 * 1024,
            start: Duration::from_secs(10),
        }
    }
}

struct Link {
    running: Box<dyn Running>,
    /// Written by a thread of its own: an extension that does not read must
    /// not hold a call past its deadline.
    to: Option<SyncSender<Vec<u8>>>,
    from: Receiver<Result<FromExtension, Failure>>,
    next: u64,
}

impl Link {
    fn open(mut running: Box<dyn Running>) -> Self {
        let (to, from) = running.link();
        let (tx, rx) = sync_channel(READ_AHEAD);
        // Ends with the extension: its output closes.
        std::thread::Builder::new()
            .name("extension-output".into())
            .spawn(move || {
                let mut from = BufReader::new(from);
                let limits = FrameLimits {
                    max_body_bytes: MAX_MESSAGE,
                    ..FrameLimits::default()
                };
                loop {
                    let message = match read_frame(&mut from, &limits) {
                        Ok(None) => return,
                        Ok(Some(body)) => serde_json::from_slice(&body)
                            .map_err(|e| Failure::Protocol(e.to_string())),
                        Err(e) => Err(Failure::Protocol(e.to_string())),
                    };
                    let last = message.is_err();
                    if tx.send(message).is_err() || last {
                        return;
                    }
                }
            })
            .expect("a thread");
        let (write, written) = sync_channel::<Vec<u8>>(WRITE_AHEAD);
        std::thread::Builder::new()
            .name("extension-input".into())
            .spawn(move || {
                let mut to = to;
                while let Ok(bytes) = written.recv() {
                    if to.write_all(&bytes).and_then(|()| to.flush()).is_err() {
                        return;
                    }
                }
            })
            .expect("a thread");
        Self {
            running,
            to: Some(write),
            from: rx,
            next: 0,
        }
    }

    fn send(
        &mut self,
        message: &ToExtension,
        until: Instant,
        cancel: &CancelToken,
    ) -> Result<(), Failure> {
        let body = serde_json::to_vec(message).expect("plain data");
        let mut frame = encode_frame(&body);
        loop {
            match self.to.as_ref().expect("open").try_send(frame) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Disconnected(_)) => {
                    return Err(Failure::Crashed(self.running.ending()));
                }
                Err(TrySendError::Full(back)) => {
                    if cancel.is_cancelled() {
                        return Err(Failure::Cancelled);
                    }
                    if Instant::now() >= until {
                        return Err(Failure::TimedOut);
                    }
                    frame = back;
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
    }

    fn call(
        &mut self,
        call: Call,
        limits: &Limits,
        grants: &Grants,
        deadline: Duration,
        cancel: &CancelToken,
    ) -> Result<Answer, Failure> {
        let until = Instant::now() + deadline;
        self.next += 1;
        let id = self.next;
        let request = ToExtension::Request {
            id,
            deadline_ms: deadline.as_millis() as u64,
            call,
        };
        self.send(&request, until, cancel)?;
        let mut host_calls = 0;
        loop {
            if cancel.is_cancelled() {
                return Err(Failure::Cancelled);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Failure::TimedOut);
            }
            match self.from.recv_timeout(left.min(LOOK)) {
                Ok(message) => match message? {
                    FromExtension::Reply { id: of, result } if of == id => {
                        return checked(result.map_err(Failure::Failed)?);
                    }
                    // Of nothing that was asked: dropped.
                    FromExtension::Reply { .. } => {}
                    FromExtension::ReadText { id, path } => {
                        host_calls += 1;
                        if host_calls > MAX_HOST_CALLS {
                            return Err(Failure::Limit("host calls"));
                        }
                        let result = grants.read_text(&path);
                        self.send(&ToExtension::Host { id, result }, until, cancel)?;
                    }
                },
                Err(RecvTimeoutError::Timeout) => {
                    if self.running.memory().is_some_and(|m| m > limits.memory) {
                        return Err(Failure::Limit("memory"));
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(Failure::Crashed(self.running.ending()));
                }
            }
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        // The input first: an idle extension is waiting there.
        self.to = None;
        self.running.stop();
    }
}

/// What an extension answers is not to be trusted either.
fn checked(answer: Answer) -> Result<Answer, Failure> {
    let many = match &answer {
        Answer::Symbols { symbols } => symbols.len(),
        Answer::Spans { spans } => spans.len(),
        _ => 0,
    };
    if many > MAX_ITEMS {
        return Err(Failure::Protocol("too many items".into()));
    }
    Ok(answer)
}

struct Job {
    generation: u64,
    ticket: u64,
    call: Call,
    deadline: Duration,
    cancel: CancelToken,
}

/// An answer, for the owner to take when it has time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub ticket: u64,
    pub result: Result<Answer, Failure>,
}

/// An installed extension. Making one costs a few words; the thread and
/// whatever the carrier needs start with the first call.
pub struct Extension {
    carrier: Arc<Mutex<Box<dyn Carrier>>>,
    limits: Limits,
    grants: Grants,
    idle: Duration,
    generation: Arc<AtomicU64>,
    /// Cancelled with the activation.
    active: CancelToken,
    jobs: Option<SyncSender<Job>>,
    done: Option<Receiver<(u64, Done)>>,
    worker: Option<std::thread::JoinHandle<()>>,
    next: u64,
}

impl Extension {
    pub fn new(carrier: Box<dyn Carrier>, limits: Limits, grants: Grants, idle: Duration) -> Self {
        Self {
            carrier: Arc::new(Mutex::new(carrier)),
            limits,
            grants,
            idle,
            generation: Arc::new(AtomicU64::new(0)),
            active: CancelToken::new(),
            jobs: None,
            done: None,
            worker: None,
            next: 0,
        }
    }

    /// Ask, without waiting. The answer comes with [`Self::poll`].
    pub fn ask(
        &mut self,
        call: Call,
        deadline: Duration,
        cancel: &CancelToken,
    ) -> Result<u64, Failure> {
        if self.jobs.is_none() {
            self.activate();
        }
        self.next += 1;
        let job = Job {
            generation: self.generation.load(Ordering::SeqCst),
            ticket: self.next,
            call,
            deadline,
            cancel: cancel.child(),
        };
        let stop = job.cancel.clone();
        self.active.on_cancel(move || stop.cancel());
        match self.jobs.as_ref().expect("active").try_send(job) {
            Ok(()) => Ok(self.next),
            Err(TrySendError::Full(_)) => Err(Failure::Busy),
            Err(TrySendError::Disconnected(_)) => Err(Failure::Off),
        }
    }

    /// The next answer of this activation, if there is one.
    pub fn poll(&self) -> Option<Done> {
        let now = self.generation.load(Ordering::SeqCst);
        let done = self.done.as_ref()?;
        while let Ok((generation, answer)) = done.try_recv() {
            if generation == now {
                return Some(answer);
            }
        }
        None
    }

    /// Ask and wait (tests and measurements; an owner thread never does).
    pub fn call(&mut self, call: Call, deadline: Duration) -> Result<Answer, Failure> {
        let ticket = self.ask(call, deadline, &CancelToken::new())?;
        let done = self.done.as_ref().expect("active");
        loop {
            let (_, d) = done.recv().map_err(|_| Failure::Off)?;
            if d.ticket == ticket {
                return d.result;
            }
        }
    }

    /// End everything it has. Returns when it is gone, and may be called
    /// again; answers that are still on their way are dropped.
    pub fn disable(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.active.cancel();
        self.active = CancelToken::new();
        self.jobs = None;
        self.done = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }

    fn activate(&mut self) {
        let (jobs, todo) = sync_channel::<Job>(MAX_WAITING);
        // Room for every call that can wait and the one that runs.
        let (tx, done) = sync_channel(MAX_WAITING + 1);
        let worker = Worker {
            carrier: Arc::clone(&self.carrier),
            limits: self.limits.clone(),
            grants: self.grants.clone(),
            idle: self.idle,
            link: None,
            starts: Vec::new(),
        };
        self.worker = Some(
            std::thread::Builder::new()
                .name("extension".into())
                .spawn(move || worker.run(&todo, &tx))
                .expect("a thread"),
        );
        self.jobs = Some(jobs);
        self.done = Some(done);
    }
}

impl Drop for Extension {
    fn drop(&mut self) {
        self.disable();
    }
}

struct Worker {
    carrier: Arc<Mutex<Box<dyn Carrier>>>,
    limits: Limits,
    grants: Grants,
    idle: Duration,
    link: Option<Link>,
    starts: Vec<Instant>,
}

impl Worker {
    fn run(mut self, todo: &Receiver<Job>, done: &SyncSender<(u64, Done)>) {
        loop {
            let job = match todo.recv_timeout(self.idle) {
                Ok(job) => job,
                Err(RecvTimeoutError::Timeout) => {
                    // Not used for a while: only this thread stays.
                    self.link = None;
                    match todo.recv() {
                        Ok(job) => job,
                        Err(_) => return,
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let result = self.one(job.call, job.deadline, &job.cancel);
            // Its own error leaves it as it was. After anything else its
            // state is unknown, so the next call gets a new one.
            if matches!(&result, Err(e) if !matches!(e, Failure::Failed(_))) {
                self.link = None;
            }
            let answer = Done {
                ticket: job.ticket,
                result,
            };
            if done.send((job.generation, answer)).is_err() {
                return;
            }
        }
    }

    fn one(
        &mut self,
        call: Call,
        deadline: Duration,
        cancel: &CancelToken,
    ) -> Result<Answer, Failure> {
        if cancel.is_cancelled() {
            return Err(Failure::Cancelled);
        }
        if self.link.is_none() {
            let now = Instant::now();
            self.starts
                .retain(|s| now.duration_since(*s) < START_WINDOW);
            if self.starts.len() >= MAX_STARTS {
                return Err(Failure::Off);
            }
            self.starts.push(now);
            let running = self
                .carrier
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .start()
                .map_err(Failure::Crashed)?;
            let mut link = Link::open(running);
            let start = self.limits.start;
            match link.call(Call::Contract, &self.limits, &self.grants, start, cancel)? {
                Answer::Contract { major, minor } if major == CONTRACT.0 && minor <= CONTRACT.1 => {
                }
                Answer::Contract { major, minor } => {
                    return Err(Failure::Incompatible {
                        wants: (major, minor),
                    });
                }
                _ => return Err(Failure::Protocol("no version".into())),
            }
            self.link = Some(link);
        }
        self.link.as_mut().expect("started").call(
            call,
            &self.limits,
            &self.grants,
            deadline,
            cancel,
        )
    }
}

/// Where the built programs are: beside this one, or beside the tests.
pub fn built(name: &str) -> PathBuf {
    let me = std::env::current_exe().expect("a path");
    let mut folder = me.parent().expect("a folder");
    if folder.ends_with("deps") {
        folder = folder.parent().expect("a folder");
    }
    folder.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

/// The component, built by `build.sh`.
pub fn component() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/wasm32-wasip2/release/ert-guest.wasm")
}

/// The same extension without the component around it, for the interpreter.
pub fn module() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/wasm32-wasip1/release/ert-guest.wasm")
}
