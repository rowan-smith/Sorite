//! The thread of one extension: takes its calls one after the other, and
//! starts, watches and ends its process.

use std::collections::VecDeque;
use std::io::Read;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ide_contracts::runtime::CancelToken;
use ide_extension_channel::{
    Answer, FromExtension, HOST_INTERFACE, INTERFACE, Load, Loaded, MAX_MESSAGE, MAX_MODULE,
    ToExtension,
};
use ide_process::supervision::{Decision, Stop, Supervision};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::link::{Faults, Heard, Link};
use crate::slots::Slot;
use crate::{Event, Failure, Job, Limit, Question, Shared, Start, Ticket, lock};

/// How long a wait lasts before cancellation and time are looked at.
const LOOK: Duration = Duration::from_millis(20);
/// Longest answer to a question, so that it fits a message however it is
/// written there.
const MAX_TOLD: usize = MAX_MESSAGE / 6 - 1024;
/// How often what it uses is read.
const MEASURE: Duration = Duration::from_millis(200);

pub(crate) struct Worker {
    start: Arc<Start>,
    shared: Arc<Mutex<Shared>>,
    events: SyncSender<Event>,
    on: CancelToken,
    supervision: Supervision,
    /// Why it stays off.
    off: Option<String>,
    run: Option<Run>,
    asked: u64,
}

/// A process that answers calls.
struct Run {
    link: Link,
    slot: Slot,
    meter: Meter,
    idle_since: Instant,
}

/// How often in a row its use may be unknown where it can be read.
const UNKNOWN: u32 = 10;

/// What it used, over the window of the limit.
struct Meter {
    pid: u32,
    faults: Arc<Mutex<Faults>>,
    unknown: u32,
    last: Instant,
    /// Processor time at a moment; the first is the oldest that counts.
    cpu: VecDeque<(Instant, Duration)>,
}

impl Meter {
    fn new(link: &Link, now: Instant) -> Self {
        Self {
            pid: link.pid(),
            faults: link.faults(),
            unknown: 0,
            last: now,
            cpu: VecDeque::from([(now, Duration::ZERO)]),
        }
    }

    fn look(&mut self, start: &Start) -> Result<(), Failure> {
        if lock(&self.faults).too_much() {
            return Err(Failure::Limit(Limit::Faults));
        }
        let now = Instant::now();
        if now.duration_since(self.last) < MEASURE {
            return Ok(());
        }
        self.last = now;
        let used = (start.meter)(self.pid);
        let limits = &start.limits;
        // Unknown is not little.
        self.unknown = if used.memory.is_some() && used.cpu.is_some() {
            0
        } else {
            self.unknown + 1
        };
        if cfg!(target_os = "linux") && self.unknown > UNKNOWN {
            return Err(Failure::Ended("what it uses cannot be read".into()));
        }
        if used
            .memory
            .is_some_and(|m| m > limits.memory + limits.around)
        {
            return Err(Failure::Limit(Limit::Memory));
        }
        if let Some(cpu) = used.cpu {
            self.cpu.push_back((now, cpu));
            // One at or before the start of the window stays.
            while self
                .cpu
                .get(1)
                .is_some_and(|(t, _)| now.duration_since(*t) >= limits.window)
            {
                self.cpu.pop_front();
            }
            let before = self.cpu.front().map_or(Duration::ZERO, |(_, c)| *c);
            if cpu.saturating_sub(before) > limits.processor {
                return Err(Failure::Limit(Limit::Processor));
            }
        }
        Ok(())
    }
}

/// When a call has to end.
struct Until<'a> {
    at: Instant,
    cancel: [&'a CancelToken; 2],
}

impl Until<'_> {
    fn over(&self) -> Option<Failure> {
        if self.cancel.iter().any(|c| c.is_cancelled()) {
            Some(Failure::Cancelled)
        } else if Instant::now() >= self.at {
            Some(Failure::TimedOut)
        } else {
            None
        }
    }

    fn within(&self, limit: Duration) -> Until<'_> {
        Until {
            at: Instant::now() + limit,
            cancel: self.cancel,
        }
    }
}

impl Worker {
    pub(crate) fn new(
        start: Arc<Start>,
        shared: Arc<Mutex<Shared>>,
        events: SyncSender<Event>,
        on: CancelToken,
    ) -> Self {
        Self {
            start,
            shared,
            events,
            on,
            supervision: Supervision::new(),
            off: None,
            run: None,
            asked: 0,
        }
    }

    pub(crate) fn run(mut self, todo: &Receiver<Job>) {
        while !self.on.is_cancelled() {
            let next = if self.run.is_some() {
                todo.recv_timeout(LOOK)
            } else {
                todo.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            match next {
                Ok(job) => {
                    let ticket = job.ticket;
                    // It holds text from outside; from here on it is shown.
                    let result = self.one(job).map_err(Failure::plain);
                    if let Err(why) = &result {
                        self.failed(why, true);
                    }
                    let _ = self.events.send(Event::Done { ticket, result });
                    (self.start.wake)();
                }
                Err(RecvTimeoutError::Timeout) => self.unused(),
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        self.end();
    }

    /// Between calls: nothing may come, and it may not go on working.
    fn unused(&mut self) {
        let Some(run) = &mut self.run else { return };
        let now = Instant::now();
        let result = match run.link.hear(Duration::ZERO) {
            Ok(Heard::Nothing) => run.meter.look(&self.start),
            Ok(Heard::Message(_)) => {
                Err(Failure::Protocol("a message that nobody asked for".into()))
            }
            Err(why) => Err(why),
        };
        if let Err(why) = result {
            self.failed(&why.plain(), false);
        } else if run.slot.wanted() || now.duration_since(run.idle_since) >= self.start.limits.idle
        {
            self.end();
        }
    }

    /// What a failure means for the process and for the next call.
    fn failed(&mut self, why: &Failure, wanted: bool) {
        lock(&self.shared).status.last_failure = Some(why.clone());
        let stop = match why {
            // Its own error leaves it as it was, and these never reached it.
            Failure::Failed(_) | Failure::Busy | Failure::Off(_) => return,
            Failure::NotStarted(_) | Failure::Refused(_) | Failure::Version { .. } => {
                Stop::LaunchFailure
            }
            _ => Stop::Crash,
        };
        // After anything else its state is unknown, and it cannot be
        // trusted to stop. The next call gets a new one.
        let ran = self.run.is_some();
        self.end();
        // The person's own cancellation is no fault of the extension.
        if *why == Failure::Cancelled || (*why == Failure::TimedOut && !ran) {
            return;
        }
        {
            let mut shared = lock(&self.shared);
            shared.note(&why.to_string(), true);
            // A fault's words are in the record already.
            if let Failure::Refused(words) = why {
                shared.note(words, false);
            }
        }
        let now = Instant::now();
        // The next call is what starts it again, never a clock.
        if self
            .supervision
            .stopped(&self.start.limits.policy, stop, wanted || ran, now)
            == Decision::GiveUp
        {
            self.off = Some(why.to_string());
            lock(&self.shared).status.off = Some(why.to_string());
        }
    }

    fn end(&mut self) {
        if let Some(run) = self.run.take() {
            let said = run.link.close();
            let mut shared = lock(&self.shared);
            shared.status.process = None;
            for line in said {
                shared.note(&line, false);
            }
        }
    }

    fn one(&mut self, job: Job) -> Result<Answer, Failure> {
        let on = self.on.clone();
        let until = Until {
            at: Instant::now() + job.deadline,
            cancel: [&job.cancel, &on],
        };
        if let Some(why) = until.over() {
            return Err(why);
        }
        if let Some(why) = &self.off {
            return Err(Failure::Off(why.clone()));
        }
        // The start has a limit of its own; the call's time begins after it.
        let until = if self.run.is_none() {
            self.begin(&until)?;
            until.within(job.deadline)
        } else {
            until
        };
        let run = self.run.as_mut().expect("begun");
        run.slot.used();
        let result = call(
            run,
            &self.start,
            &self.shared,
            &self.events,
            &mut self.asked,
            job.ticket,
            job.name,
            job.input,
            job.deadline,
            &until,
        );
        run.slot.idle();
        run.idle_since = Instant::now();
        result
    }

    fn begin(&mut self, until: &Until<'_>) -> Result<(), Failure> {
        // Started again only after a while.
        while !self.supervision.restart_due(Instant::now())
            && self.supervision.restart_at().is_some()
        {
            if let Some(why) = until.over() {
                return Err(match why {
                    Failure::TimedOut => Failure::Busy,
                    other => other,
                });
            }
            std::thread::sleep(LOOK);
        }
        // Before it takes a place from others: its folder may be slow.
        let module = read(&self.start)?;
        let mut why = None;
        let slot = self
            .start
            .slots
            .take(|| {
                why = until.over();
                why.is_some()
            })
            .ok_or(match why {
                Some(Failure::Cancelled) => Failure::Cancelled,
                _ => Failure::Busy,
            })?;
        let mut link = Link::open(&self.start)?;
        let now = Instant::now();
        self.supervision.started(now);
        {
            let mut shared = lock(&self.shared);
            shared.status.starts += 1;
            shared.status.process = Some(link.pid());
        }
        let mut meter = Meter::new(&link, now);
        let until = until.within(self.start.limits.start);
        let ready = greet(&mut link, &mut meter, &self.start, &module, &until);
        // Kept also when it failed, so that it is ended like any other.
        self.run = Some(Run {
            link,
            slot,
            meter,
            idle_since: now,
        });
        ready
    }
}

/// The extension's file, if it is still the one that was installed. The
/// bytes that were compared are the ones that are sent.
fn read(start: &Start) -> Result<Vec<u8>, Failure> {
    let not = |why: &str| Failure::NotStarted(why.to_owned());
    let mut bytes = Vec::new();
    let mut options = std::fs::File::options();
    options.read(true);
    // Opening or reading a pipe or a device could wait for ever.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        rustix::fs::OFlags::NONBLOCK.bits().cast_signed(),
    );
    let file = options
        .open(&start.module)
        .map_err(|e| not(&format!("its file cannot be read: {e}")))?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(not("its file is no ordinary file"));
    }
    file.take(MAX_MODULE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| not(&format!("its file cannot be read: {e}")))?;
    if bytes.len() > MAX_MODULE {
        return Err(not("its file is larger than 16 MiB"));
    }
    if Sha256::digest(&bytes).as_slice() != start.digest {
        return Err(not("its file changed since it was installed"));
    }
    Ok(bytes)
}

/// The next message, while time and limits allow.
fn hear(
    link: &mut Link,
    meter: &mut Meter,
    start: &Start,
    until: &Until<'_>,
) -> Result<Vec<u8>, Failure> {
    loop {
        if let Some(why) = until.over() {
            return Err(why);
        }
        if let Heard::Message(body) = link.hear(LOOK)? {
            return Ok(body);
        }
        meter.look(start)?;
    }
}

fn message<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, Failure> {
    // The error would repeat what the extension wrote.
    serde_json::from_slice(body)
        .map_err(|e| Failure::Protocol(format!("not understood at byte {}", e.column())))
}

fn greet(
    link: &mut Link,
    meter: &mut Meter,
    start: &Start,
    module: &[u8],
    until: &Until<'_>,
) -> Result<(), Failure> {
    let load = Load {
        version: HOST_INTERFACE,
        memory: start.limits.memory,
    };
    link.send(&load, || stop(meter, start, until))?;
    link.send_bytes(module, || stop(meter, start, until))?;
    match message(&hear(link, meter, start, until)?)? {
        // Where the system can hold the program, it has to (EM-016C).
        Loaded::Yes {
            version: HOST_INTERFACE,
            confined,
        } => {
            if !confined && (cfg!(target_os = "linux") || !start.unheld) {
                return Err(Failure::NotStarted(
                    "extensions with code cannot run on this system yet: it does not hold them back as well".into(),
                ));
            }
        }
        Loaded::Yes { version, .. } | Loaded::Version { version } => {
            return Err(Failure::NotStarted(format!(
                "the program that runs extensions is of version {version}, Sorite needs {HOST_INTERFACE}: install Sorite again"
            )));
        }
        Loaded::Refused { why } => return Err(Failure::Refused(why)),
    }
    let hello = ToExtension::Hello { version: INTERFACE };
    link.send(&hello, || stop(meter, start, until))?;
    match message(&hear(link, meter, start, until)?)? {
        FromExtension::Hello { version } if INTERFACE.serves(version) => Ok(()),
        FromExtension::Hello { version } => Err(Failure::Version { wants: version }),
        _ => Err(Failure::Protocol("no version".into())),
    }
}

/// Why a wait for the extension or for Sorite ends.
fn stop(meter: &mut Meter, start: &Start, until: &Until<'_>) -> Option<Failure> {
    until.over().or_else(|| meter.look(start).err())
}

#[allow(clippy::too_many_arguments)]
fn call(
    run: &mut Run,
    start: &Start,
    shared: &Mutex<Shared>,
    events: &SyncSender<Event>,
    asked: &mut u64,
    ticket: Ticket,
    name: String,
    input: Value,
    deadline: Duration,
    until: &Until<'_>,
) -> Result<Answer, Failure> {
    let id = ticket.0;
    let sent = ToExtension::Call {
        id,
        name,
        input,
        deadline_ms: u64::try_from(deadline.as_millis()).unwrap_or(u64::MAX),
    };
    let meter = &mut run.meter;
    run.link.send(&sent, || stop(meter, start, until))?;
    let mut requests = 0;
    loop {
        let body = hear(&mut run.link, meter, start, until)?;
        // It may also talk without a pause.
        meter.look(start)?;
        let mut counts = || {
            requests += 1;
            if requests > start.limits.requests {
                Err(Failure::Limit(Limit::Requests))
            } else {
                Ok(())
            }
        };
        match message(&body)? {
            FromExtension::Answer { id: of, result } if of == id => {
                return result.map(Answer::bounded).map_err(Failure::Failed);
            }
            FromExtension::Log { line } => {
                counts()?;
                lock(shared).note(&line, false);
            }
            FromExtension::Ask { id, ask } => {
                counts()?;
                *asked += 1;
                let (reply, answer) = sync_channel(1);
                let cancel = CancelToken::new();
                let question = Question {
                    ticket,
                    ask,
                    cancel: cancel.clone(),
                    reply,
                };
                let result = if events.try_send(Event::Asked(question)).is_ok() {
                    (start.wake)();
                    match wait(&answer, || stop(meter, start, until)) {
                        Ok(result) => result,
                        Err(why) => {
                            cancel.cancel();
                            return Err(why);
                        }
                    }
                } else {
                    Err("Sorite is busy".into())
                };
                // Too long for a message is an answer too: it waits for one.
                let long = result.as_ref().is_ok_and(|t| t.len() > MAX_TOLD);
                let result = if long {
                    Err("the answer is longer than a message may be; ask for less".into())
                } else {
                    result.map_err(|why| crate::plain(&why))
                };
                let told = ToExtension::Told { id, result };
                run.link.send(&told, || stop(meter, start, until))?;
            }
            FromExtension::Answer { .. } | FromExtension::Hello { .. } => {
                return Err(Failure::Protocol("an answer that nobody waits for".into()));
            }
        }
    }
}

/// The owner's answer. A question it drops is refused.
fn wait(
    answer: &Receiver<Result<String, String>>,
    mut stop: impl FnMut() -> Option<Failure>,
) -> Result<Result<String, String>, Failure> {
    loop {
        if let Some(why) = stop() {
            return Err(why);
        }
        match answer.recv_timeout(LOOK) {
            Ok(result) => return Ok(result),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Ok(Err("Sorite did not answer this".into()));
            }
        }
    }
}
