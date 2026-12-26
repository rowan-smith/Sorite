//! The connection to a workspace host: the input and output of a program
//! that Sorite started and supervises.
//!
//! What arrives is untrusted. A message that is too long, too deep, not
//! known or out of its bounds ends the connection, and so do more messages
//! than a host has reason to send. Nothing here waits: the window asks for
//! what has arrived.

use std::ffi::OsString;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::time::{Duration, Instant};

use ide_process::{EnvPolicy, Input, OutputMode, Owner, ProcessHandle, ProcessSpec, Supervisor};

use crate::protocol::{FromHost, MAX_ASKED, ToHost, receive, send};

/// Messages read ahead. A window that is busy lets the host wait.
const AHEAD: usize = 4;
/// Messages a second a host may send, on average, and at once.
const RATE: f64 = 400.0;
const BURST: f64 = 1_600.0;

/// How long a host may take to end what it started.
const ENDING: Duration = Duration::from_secs(5);

/// How a workspace host is started. It is all the protocol's user has to
/// know of a kind of place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

/// What came next.
#[derive(Debug)]
pub enum Arrived {
    Message(FromHost),
    /// Nothing more will come, and why.
    Lost(String),
}

/// How to connect, as often as it is needed.
pub type Dial = Box<dyn Fn(Arc<dyn Fn() + Send + Sync>) -> Result<Link, String> + Send>;

/// Connect by starting `program`.
pub fn starting(program: Program) -> Dial {
    let supervisor = Supervisor::new();
    Box::new(move |wake| Link::start(&supervisor, &program, wake))
}

/// A started host. Dropping it ends the host's process tree.
pub struct Link {
    /// Dropped first when the connection ends: the host sees the end of its
    /// input and ends what it started.
    out: Option<SyncSender<ToHost>>,
    arrived: Receiver<Arrived>,
    process: Option<Arc<ProcessHandle>>,
    lost: bool,
    allowed: f64,
    counted: Instant,
}

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Link")
            .field("lost", &self.lost)
            .finish_non_exhaustive()
    }
}

impl Link {
    /// Start `program` here. It is Sorite's own way to the place, so it runs
    /// on this machine; the folder's programs run there. `wake` is called
    /// when something arrived.
    pub fn start(
        supervisor: &Supervisor,
        program: &Program,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String> {
        let cwd = ide_process::neutral_folder();
        let owner = Owner {
            workspace: cwd.clone(),
            provider: "workspace-host".into(),
            operation: 0,
        };
        let mut spec = ProcessSpec::new(&program.program, cwd, owner).args(&program.args);
        // Nothing of this machine's variables that looks like a secret.
        spec.env_policy = EnvPolicy::Minimal;
        spec.stdin = Input::Piped;
        spec.stdout = OutputMode::Piped;
        let mut process = supervisor.spawn(spec, None).map_err(|e| e.to_string())?;
        let input = process.take_stdout().ok_or("the host has no output")?;
        let output = process.take_stdin().ok_or("the host has no input")?;
        let mut link = Self::over(input, output, wake);
        link.process = Some(Arc::new(process));
        Ok(link)
    }

    /// The same over any two streams.
    pub fn over(
        input: impl Read + Send + 'static,
        output: impl Write + Send + 'static,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        // One for the greeting; a question and its cancellation each.
        let (out, asked) = sync_channel::<ToHost>(2 * MAX_ASKED + 1);
        let (heard, arrived) = sync_channel::<Arrived>(AHEAD);
        std::thread::spawn(move || {
            let mut output = BufWriter::new(output);
            while let Ok(message) = asked.recv() {
                if send(&mut output, &message).is_err() {
                    // The reader sees the end and says so.
                    return;
                }
            }
        });
        std::thread::spawn(move || {
            let mut input = BufReader::new(input);
            loop {
                let next = match receive::<FromHost>(&mut input) {
                    Ok(Some(message)) => Arrived::Message(message),
                    Ok(None) => Arrived::Lost("the workspace host ended".into()),
                    Err(why) => Arrived::Lost(why),
                };
                let end = matches!(next, Arrived::Lost(_));
                if heard.send(next).is_err() {
                    return;
                }
                wake();
                if end {
                    return;
                }
            }
        });
        Self {
            out: Some(out),
            arrived,
            process: None,
            lost: false,
            allowed: BURST,
            counted: Instant::now(),
        }
    }

    /// Hand over a message; `false` when it could not be.
    pub fn say(&mut self, message: ToHost) -> bool {
        // Refused when more is open than may be, or the host takes nothing.
        self.out
            .as_ref()
            .is_some_and(|out| out.try_send(message).is_ok())
    }

    /// What arrived, if anything. After [`Arrived::Lost`] nothing comes.
    pub fn next(&mut self, now: Instant) -> Option<Arrived> {
        if self.lost {
            return None;
        }
        let arrived = match self.arrived.try_recv() {
            Ok(arrived) => arrived,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Arrived::Lost("the workspace host ended".into()),
        };
        let since = now.saturating_duration_since(self.counted).as_secs_f64();
        self.counted = now;
        self.allowed = (self.allowed + since * RATE).min(BURST) - 1.0;
        let arrived = match arrived {
            Arrived::Message(_) if self.allowed < 0.0 => {
                Arrived::Lost("the workspace host sends too much".into())
            }
            Arrived::Lost(why) => Arrived::Lost(self.explained(why)),
            message => message,
        };
        self.lost = matches!(arrived, Arrived::Lost(_));
        Some(arrived)
    }

    /// `why` with what the program itself said last, which for a missing
    /// host is the only thing that helps.
    fn explained(&self, why: String) -> String {
        let Some(process) = &self.process else {
            return why;
        };
        process.wait_timeout(Duration::from_millis(100));
        match process.stderr_tail().last() {
            Some(line) if !line.trim().is_empty() => format!("{why}: {}", line.trim()),
            _ => why,
        }
    }

    /// Kill the host at once, as a crash would.
    #[doc(hidden)]
    pub fn kill_for_test(&self) {
        if let Some(process) = &self.process {
            process.kill();
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        drop(self.out.take());
        let Some(process) = self.process.take() else {
            return;
        };
        // The host needs a moment to end its programs; the window does not
        // wait for it. Dropping the handle kills what is left.
        std::thread::spawn(move || {
            process.wait_timeout(ENDING);
        });
    }
}
