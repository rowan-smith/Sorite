//! A started process and the two threads that read and write its pipes.
//! Neither can hold a call: messages are handed over through short queues.

use std::io::BufReader;
use std::io::Write;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant};

use ide_extension_channel::{MAX_MESSAGE, exit, frame, receive};
use ide_process::{ExitReport, Input, OutputMode, Owner, ProcessHandle, ProcessSpec};
use serde::Serialize;

use crate::{Failure, Limit, Start};

/// Messages read ahead of what was looked at.
const READ_AHEAD: usize = 4;
/// Messages written ahead of what the extension has read.
const WRITE_AHEAD: usize = 2;

pub(crate) struct Link {
    process: ProcessHandle,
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
        let mut process = start
            .supervisor
            .spawn(spec, None)
            .map_err(|e| not(e.to_string()))?;
        let (Some(mut stdin), Some(stdout)) = (process.take_stdin(), process.take_stdout()) else {
            return Err(not("no pipes".into()));
        };
        let (tx, from) = sync_channel(READ_AHEAD);
        let (to, written) = sync_channel::<Vec<u8>>(WRITE_AHEAD);
        let link = Self {
            process,
            to: Some(to),
            from,
        };
        // Both end with the process: its pipes close.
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
            Some(report) => ended(&report),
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
        self.process.stderr_tail()
    }
}

fn ended(report: &ExitReport) -> Failure {
    match report.code {
        Some(exit::MEMORY) => Failure::Limit(Limit::Memory),
        Some(exit::ENDED | 0) => Failure::Ended("it stopped by itself".into()),
        Some(exit::FAULT) => Failure::Ended(
            report
                .stderr_tail
                .last()
                .cloned()
                .unwrap_or_else(|| "a fault".into()),
        ),
        Some(exit::PROTOCOL) => Failure::Protocol("the program that runs it is another".into()),
        _ => Failure::Ended(report.status.clone()),
    }
}
