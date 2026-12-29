//! A started process and the two threads that read and write its pipes.
//! Neither can hold a call: messages are handed over through short queues.

use std::collections::VecDeque;
use std::io::{BufReader, Read, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ide_extension_channel::{MAX_MESSAGE, exit, frame, receive};
use ide_process::redaction::{Profile, redact};
use ide_process::{
    EnvPolicy, ErrorMode, ExitReport, Input, OutputMode, Owner, ProcessHandle, ProcessSpec,
};
use serde::Serialize;

use crate::{Failure, Limit, Start, lock};

/// Messages read ahead of what was looked at.
const READ_AHEAD: usize = 4;
/// Messages written ahead of what the extension has read.
const WRITE_AHEAD: usize = 2;

/// What an extension may write about its faults while it runs. Reading it
/// costs Sorite time that no limit of the extension's own process sees.
const MAX_FAULTS: usize = 1024 * 1024;
/// The end of it that is kept.
const KEPT_FAULTS: usize = 8 * 1024;

/// What it wrote about its faults. Taken as bytes: nothing is made of them
/// before somebody asks.
#[derive(Debug, Default)]
pub(crate) struct Faults {
    last: VecDeque<u8>,
    written: usize,
    /// Nothing more comes.
    ended: bool,
}

impl Faults {
    pub(crate) fn too_much(&self) -> bool {
        self.written > MAX_FAULTS
    }

    /// The last lines, without what looks like a secret.
    fn lines(&self) -> Vec<String> {
        let bytes: Vec<u8> = self.last.iter().copied().collect();
        let (text, _) = redact(&String::from_utf8_lossy(&bytes), Profile::Log);
        // The first line of the ring may have lost its beginning.
        let cut = usize::from(self.written > self.last.len());
        let lines = text.lines().skip(cut).filter(|l| !l.trim().is_empty());
        lines.map(str::to_owned).collect()
    }
}

/// Read until the end, or until it is too much. Then the pipe closes.
fn read_faults(mut from: impl Read, faults: &Mutex<Faults>) {
    let mut piece = vec![0; 64 * 1024];
    loop {
        let n = match from.read(&mut piece) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Ok(n) => n,
            Err(_) => 0,
        };
        let mut faults = lock(faults);
        faults.written += n;
        faults.last.extend(&piece[..n]);
        let old = faults.last.len().saturating_sub(KEPT_FAULTS);
        faults.last.drain(..old);
        if n == 0 || faults.too_much() {
            faults.ended = true;
            return;
        }
        drop(faults);
        // Small pieces add up in the pipe, instead of one turn for each.
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub(crate) struct Link {
    process: ProcessHandle,
    faults: Arc<Mutex<Faults>>,
    /// `None` once it is being ended.
    to: Option<SyncSender<Vec<u8>>>,
    from: Receiver<Result<Vec<u8>, String>>,
}

/// What came, if anything.
pub(crate) enum Heard {
    Message(Vec<u8>),
    Nothing,
}

impl Link {
    pub(crate) fn open(start: &Start) -> Result<Self, Failure> {
        let not = |why: String| Failure::NotStarted(why);
        let folder = ide_process::neutral_folder();
        let owner = Owner {
            workspace: folder.clone(),
            provider: format!("extension {}", start.id),
            operation: 0,
        };
        let mut spec = ProcessSpec::new(&start.program, folder, owner);
        spec.stdin = Input::Piped;
        spec.stdout = OutputMode::Piped;
        spec.stderr = ErrorMode::Piped;
        // It needs none, and some name a person, a folder or a password.
        spec.env_policy = EnvPolicy::Nothing;
        let mut process = start
            .supervisor
            .spawn(spec, None)
            .map_err(|e| not(e.to_string()))?;
        let (Some(mut stdin), Some(stdout), Some(stderr)) = (
            process.take_stdin(),
            process.take_stdout(),
            process.take_stderr(),
        ) else {
            return Err(not("no pipes".into()));
        };
        let faults = Arc::new(Mutex::new(Faults::default()));
        let (tx, from) = sync_channel(READ_AHEAD);
        let (to, written) = sync_channel::<Vec<u8>>(WRITE_AHEAD);
        let link = Self {
            process,
            faults: Arc::clone(&faults),
            to: Some(to),
            from,
        };
        // All three end with the process: its pipes close.
        std::thread::Builder::new()
            .name("extension-faults".into())
            .spawn(move || read_faults(stderr, &faults))
            .map_err(|e| not(e.to_string()))?;
        std::thread::Builder::new()
            .name("extension-output".into())
            .spawn(move || {
                let mut stdout = BufReader::new(stdout);
                loop {
                    let message = match receive(&mut stdout, MAX_MESSAGE) {
                        Ok(None) => return,
                        Ok(Some(body)) => Ok(body),
                        Err(e) => Err(e.to_string()),
                    };
                    let last = message.is_err();
                    if tx.send(message).is_err() || last {
                        return;
                    }
                }
            })
            .map_err(|e| not(e.to_string()))?;
        std::thread::Builder::new()
            .name("extension-input".into())
            .spawn(move || {
                while let Ok(bytes) = written.recv() {
                    if stdin
                        .write_all(&bytes)
                        .and_then(|()| stdin.flush())
                        .is_err()
                    {
                        return;
                    }
                }
            })
            .map_err(|e| not(e.to_string()))?;
        Ok(link)
    }

    pub(crate) fn pid(&self) -> u32 {
        self.process.pid()
    }

    pub(crate) fn faults(&self) -> Arc<Mutex<Faults>> {
        Arc::clone(&self.faults)
    }

    /// The last lines about its faults. After its end the reader may still
    /// be on its way.
    fn fault_lines(&self) -> Vec<String> {
        let until = Instant::now() + Duration::from_millis(500);
        while !lock(&self.faults).ended && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        lock(&self.faults).lines()
    }

    /// Hand a message over; `stop` says when to give up.
    pub(crate) fn send(
        &mut self,
        message: &impl Serialize,
        stop: impl FnMut() -> Option<Failure>,
    ) -> Result<(), Failure> {
        let body = serde_json::to_vec(message).map_err(|e| Failure::Failed(e.to_string()))?;
        if body.len() > MAX_MESSAGE {
            return Err(Failure::Failed("the call is longer than 1 MiB".into()));
        }
        self.send_bytes(&body, stop)
    }

    pub(crate) fn send_bytes(
        &mut self,
        body: &[u8],
        mut stop: impl FnMut() -> Option<Failure>,
    ) -> Result<(), Failure> {
        let mut frame = frame(body);
        loop {
            match self.to.as_ref().expect("open").try_send(frame) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Disconnected(_)) => return Err(self.ending()),
                Err(TrySendError::Full(back)) => {
                    if let Some(why) = stop() {
                        return Err(why);
                    }
                    frame = back;
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
    }

    /// The next message, waiting no longer than `most`.
    pub(crate) fn hear(&mut self, most: Duration) -> Result<Heard, Failure> {
        match self.from.recv_timeout(most) {
            Ok(Ok(body)) => Ok(Heard::Message(body)),
            Ok(Err(why)) => Err(Failure::Protocol(why)),
            Err(RecvTimeoutError::Timeout) => Ok(Heard::Nothing),
            Err(RecvTimeoutError::Disconnected) => Err(self.ending()),
        }
    }

    /// Why it closed its end.
    fn ending(&mut self) -> Failure {
        match self.process.wait_timeout(Duration::from_secs(1)) {
            None => Failure::Ended("it closed its output".into()),
            Some(report) => ended(&report, self.fault_lines().last()),
        }
    }

    /// End it and wait until it is gone. What it said about its faults.
    pub(crate) fn close(mut self) -> Vec<String> {
        // The input first: an idle extension is waiting there.
        self.to = None;
        self.process.kill();
        let until = Instant::now() + Duration::from_secs(5);
        while !self.process.is_finished() && Instant::now() < until {
            self.process.wait_timeout(Duration::from_millis(100));
        }
        self.fault_lines()
    }
}

fn ended(report: &ExitReport, said: Option<&String>) -> Failure {
    match report.code {
        Some(exit::MEMORY) => Failure::Limit(Limit::Memory),
        Some(exit::ENDED | 0) => Failure::Ended("it stopped by itself".into()),
        Some(exit::FAULT) => Failure::Fault(said.cloned().unwrap_or_default()),
        Some(exit::NOT_CONFINED) => Failure::NotStarted(format!(
            "this system cannot hold extensions back ({})",
            said.map_or("no reason given", |l| l)
        )),
        Some(exit::PROTOCOL) => Failure::Protocol("the program that runs it is another".into()),
        _ => Failure::Ended(report.status.clone()),
    }
}
