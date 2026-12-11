//! A supervised debug adapter process and its bounded stdio transport.
//!
//! A reader thread validates frames and messages and hands them to the
//! owner through a bounded queue (back-pressure: the reader waits, so
//! order is never lost). A writer thread sends queued frames; a full
//! outgoing queue means the adapter stopped reading, which fails the
//! session instead of blocking the caller.
//!
//! Requests the adapter sends to the client ("reverse requests") are
//! answered on the reader thread with an error: this client advertises
//! none of them (`runInTerminal`, `startDebugging`), so a well-behaved
//! adapter never sends one, and nothing an adapter asks for is executed.

use std::io::{BufReader, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use ide_process::framing::{FrameLimits, read_frame};
use ide_process::{
    EnvPolicy, ExitReport, Input, OutputMode, Owner, ProcessHandle, ProcessSpec, Supervisor,
};
use serde_json::Value;

use crate::protocol::{Message, frame};

/// How to start an adapter: a typed argv, never a shell line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
}

/// What the reader thread reports.
#[derive(Debug)]
pub enum Incoming {
    Message(Message),
    /// A reverse request was refused (for the console).
    Refused {
        command: String,
    },
    /// The stream ended (`None`) or broke (`Some(reason)`); nothing more
    /// will arrive.
    Closed(Option<String>),
}

pub(crate) type Waker = Arc<dyn Fn() + Send + Sync>;

/// A running adapter.
#[derive(Debug)]
pub struct Connection {
    process: ProcessHandle,
    outgoing: Sender<Vec<u8>>,
    pub(crate) incoming: Receiver<Incoming>,
    /// Shared with the reader, which numbers its replies to reverse
    /// requests from the same sequence.
    seq: Arc<AtomicI64>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectionError {
    #[error(transparent)]
    Spawn(#[from] ide_process::SpawnError),
    #[error("the debug adapter is not reading its input")]
    Overloaded,
    #[error("the debug adapter has stopped")]
    Closed,
}

impl Connection {
    /// Start the adapter. The caller has checked workspace trust.
    pub fn spawn(
        command: &AdapterCommand,
        target: &ide_process::ExecutionTarget,
        owner: Owner,
        supervisor: &Supervisor,
        frame_limits: FrameLimits,
        queue: usize,
        waker: Option<Waker>,
    ) -> Result<Self, ConnectionError> {
        let mut spec = ProcessSpec::new(&command.program, &command.cwd, owner).args(&command.args);
        // Debuggees inherit the environment (minus secret-looking
        // variables) as they would from a terminal.
        spec.env_policy = EnvPolicy::InheritWithoutSecrets;
        spec.env = command
            .env
            .iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect();
        spec.stdin = Input::Piped;
        spec.stdout = OutputMode::Piped;
        spec.stderr_lines = 40;
        spec.target = target.clone();
        let mut process = supervisor.spawn(spec, waker.clone())?;
        let stdin = process.take_stdin().expect("stdin is piped");
        let stdout = process.take_stdout().expect("stdout is piped");
        let queue = queue.max(1);
        let (outgoing, outgoing_rx) = bounded::<Vec<u8>>(queue);
        let (incoming_tx, incoming) = bounded::<Incoming>(queue);
        let seq = Arc::new(AtomicI64::new(1));

        let writer_closed = incoming_tx.clone();
        let writer_waker = waker.clone();
        std::thread::Builder::new()
            .name("dap-writer".into())
            .spawn(move || {
                let mut stdin = stdin;
                for bytes in outgoing_rx {
                    if let Err(err) = stdin.write_all(&bytes).and_then(|()| stdin.flush()) {
                        let _ = writer_closed
                            .send(Incoming::Closed(Some(format!("writing failed: {err}"))));
                        if let Some(w) = &writer_waker {
                            w();
                        }
                        return;
                    }
                }
            })
            .expect("spawn dap writer");

        let replies = outgoing.clone();
        let reader_seq = Arc::clone(&seq);
        std::thread::Builder::new()
            .name("dap-reader".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let wake = || {
                    if let Some(w) = &waker {
                        w();
                    }
                };
                loop {
                    let item = match read_frame(&mut reader, &frame_limits) {
                        Ok(None) => Incoming::Closed(None),
                        Err(err) => Incoming::Closed(Some(err.to_string())),
                        Ok(Some(bytes)) => match Message::parse(&bytes) {
                            Err(err) => Incoming::Closed(Some(err.to_string())),
                            Ok(Message::Request { seq, command, .. }) => {
                                let reply = Message::Response {
                                    seq: reader_seq.fetch_add(1, Ordering::Relaxed),
                                    request_seq: seq,
                                    success: false,
                                    command: command.clone(),
                                    message: Some(format!(
                                        "`{command}` is not supported by this client"
                                    )),
                                    body: Value::Null,
                                };
                                let _ = replies.try_send(frame(&reply));
                                Incoming::Refused { command }
                            }
                            Ok(message) => Incoming::Message(message),
                        },
                    };
                    let closed = matches!(item, Incoming::Closed(_));
                    if incoming_tx.send(item).is_err() {
                        return;
                    }
                    wake();
                    if closed {
                        return;
                    }
                }
            })
            .expect("spawn dap reader");
        Ok(Self {
            process,
            outgoing,
            incoming,
            seq,
        })
    }

    /// Queue a request; returns its sequence number.
    pub fn request(&self, command: &str, arguments: Value) -> Result<i64, ConnectionError> {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let message = Message::Request {
            seq,
            command: command.to_owned(),
            arguments,
        };
        match self.outgoing.try_send(frame(&message)) {
            Ok(()) => Ok(seq),
            Err(TrySendError::Full(_)) => Err(ConnectionError::Overloaded),
            Err(TrySendError::Disconnected(_)) => Err(ConnectionError::Closed),
        }
    }

    pub fn pid(&self) -> u32 {
        self.process.pid()
    }

    pub fn terminate(&self, grace: Duration) {
        self.process.terminate(grace);
    }

    pub fn kill(&self) {
        self.process.kill();
    }

    pub fn exit_report(&self) -> Option<ExitReport> {
        self.process.try_report()
    }

    pub fn stderr_tail(&self) -> Vec<String> {
        self.process.stderr_tail()
    }
}
