//! Supervised containment of agent-held process trees (ADR 0102).
//!
//! On Linux and macOS an agent-held tree is started by a supervisor
//! process of its own ([`supervisor`]), which outlives Sorite long enough
//! to remove the tree when Sorite dies. Sorite talks to it over a socket
//! pair ([`protocol`]); the tree's stdin, stdout and stderr are pipes
//! Sorite creates and passes to the supervisor, so protocol traffic goes
//! directly between Sorite and the adapter.
//!
//! Nothing here runs until the first agent-held tree starts: no thread, no
//! process, no file.

pub mod protocol;
pub mod supervisor;
mod wire;

use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command as Spawn, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use protocol::{Command, MAX_OUTSTANDING, Reply, VERSION};

/// Every command needs an acknowledgement within this (ADR 0102 health).
pub const ACK_WITHIN: Duration = Duration::from_secs(2);
/// After a stop request, how long the supervisor has to finish cleanup
/// before Sorite kills the supervisor itself.
pub const CLEANUP_WITHIN: Duration = Duration::from_secs(5);

/// How to start a supervisor: the application's own executable with
/// `--process-supervisor`, or a test binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupervisorProgram {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

static PROGRAM: Mutex<Option<SupervisorProgram>> = Mutex::new(None);

/// Configure the supervisor program (the application at start, tests in
/// their fixtures). Without one, agent-held trees are refused: they never
/// fall back to an uncontained start.
pub fn set_supervisor_program(program: Option<SupervisorProgram>) {
    *crate::lock(&PROGRAM) = program;
}

pub fn supervisor_program() -> Option<SupervisorProgram> {
    crate::lock(&PROGRAM).clone()
}

/// The tree's stdio as the supervisor receives it.
pub(crate) struct Stdio3 {
    pub stdin: OwnedFd,
    pub stdout: OwnedFd,
    pub stderr: OwnedFd,
}

/// What a start sends: the program and its final arguments, directory
/// and environment (already filtered by the caller).
pub(crate) struct StartRequest {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    pub env: Vec<(OsString, OsString)>,
}

#[derive(Debug, Default)]
struct Inner {
    /// Commands waiting for an acknowledgement: deadline, then the reply.
    outstanding: HashMap<u64, (Instant, Option<Reply>)>,
    root_status: Option<(Option<i32>, Option<i32>)>,
    residual: Option<Vec<(u32, u64)>>,
    /// The supervisor stopped answering, closed the socket or broke the
    /// protocol.
    failed: Option<String>,
    /// A stop request was sent; when cleanup must have finished.
    stopping_until: Option<Instant>,
}

/// Sorite's side of one supervisor.
pub(crate) struct Control {
    socket: UnixStream,
    generation: Mutex<u64>,
    next_seq: Mutex<u64>,
    inner: Mutex<Inner>,
    changed: Condvar,
    /// What the supervisor reported it set up.
    pub notes: Vec<String>,
    /// The root's pid and start time.
    pub root: (u32, u64),
    pub supervisor_pid: u32,
    /// Called (from the reader thread) when the supervisor must be killed
    /// because it stopped answering.
    on_hang: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl std::fmt::Debug for Control {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Control")
            .field("root", &self.root)
            .field("notes", &self.notes)
            .finish()
    }
}

/// Spawns supervisors from one long-lived thread: Linux delivers the
/// parent-death signal when the *thread* that started a child exits.
type SpawnRequest = (Spawn, mpsc::Sender<io::Result<Child>>);

fn spawner() -> &'static Mutex<mpsc::Sender<SpawnRequest>> {
    static SPAWNER: OnceLock<Mutex<mpsc::Sender<SpawnRequest>>> = OnceLock::new();
    SPAWNER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<SpawnRequest>();
        crate::spawn_thread("proc-supervisor-spawner", move || {
            for (mut command, reply) in rx {
                let _ = reply.send(crate::spawn_retrying_busy(&mut command));
            }
        });
        Mutex::new(tx)
    })
}

fn spawn_on_spawner(command: Spawn) -> io::Result<Child> {
    let (tx, rx) = mpsc::channel();
    crate::lock(spawner())
        .send((command, tx))
        .map_err(|_| io::Error::other("the supervisor spawner is gone"))?;
    rx.recv()
        .map_err(|_| io::Error::other("the supervisor spawner is gone"))?
}

fn send(socket: &UnixStream, command: &Command, fds: &[BorrowedFd<'_>]) -> io::Result<()> {
    let frame = command
        .encode()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "request too large"))?;
    wire::send(socket, &frame, fds)
}

fn recv_within(socket: &UnixStream, within: Duration) -> io::Result<Reply> {
    socket.set_read_timeout(Some(within))?;
    let result = wire::recv(socket);
    socket.set_read_timeout(None)?;
    match result {
        Ok(Some((body, fds))) => {
            if !fds.is_empty() {
                return Err(io::Error::other("unexpected descriptors"));
            }
            Reply::decode(&body).map_err(io::Error::other)
        }
        Ok(None) => Err(io::Error::other("the supervisor closed the connection")),
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) =>
        {
            Err(io::Error::other("the supervisor did not answer within 2 s"))
        }
        Err(err) => Err(err),
    }
}

/// A fresh tree identity: 128 bits from the standard library's random
/// hash keys, the time and a counter; unique per tree, not a secret.
pub(crate) fn tree_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut parts = [0u64; 2];
    for (i, part) in parts.iter_mut().enumerate() {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(nanos);
        h.write_u64(n);
        h.write_u32(std::process::id());
        h.write_usize(i);
        *part = h.finish();
    }
    format!("{:016x}{:016x}", parts[0], parts[1])
}

/// This process's start time as the supervisor checks it.
fn own_start() -> u64 {
    supervisor::start_time(std::process::id()).unwrap_or(0)
}

/// A started supervisor, before its root is started.
pub(crate) struct Launch {
    pub child: Child,
    socket: UnixStream,
    notes: Vec<String>,
}

/// Start a supervisor for tree `tree` and wait for it to be ready.
pub(crate) fn launch(tree: &str, generation: u64) -> io::Result<Launch> {
    let program = supervisor_program().ok_or_else(|| {
        io::Error::other("process containment is not available (no supervisor program)")
    })?;
    // `std` creates the pair close-on-exec: no other child of Sorite holds
    // either end and delays the supervisor's end of file.
    let (ours, theirs) = UnixStream::pair()?;
    let mut command = Spawn::new(&program.program);
    command
        .args(&program.args)
        .env_clear()
        .stdin(Stdio::from(OwnedFd::from(theirs)))
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::platform::prepare(&mut command);
    let mut child = spawn_on_spawner(command)?;
    let ready = (|| {
        send(
            &ours,
            &Command::Hello {
                version: VERSION,
                parent_pid: std::process::id(),
                parent_start: own_start(),
                tree: tree.to_owned(),
                generation,
            },
            &[],
        )?;
        match recv_within(&ours, ACK_WITHIN)? {
            Reply::Ready { version, notes, .. } if version == VERSION => Ok(notes),
            Reply::Ready { .. } => Err(io::Error::other("supervisor protocol version")),
            other => Err(io::Error::other(format!(
                "unexpected supervisor reply {other:?}"
            ))),
        }
    })();
    match ready {
        Ok(notes) => Ok(Launch {
            child,
            socket: ours,
            notes,
        }),
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(err)
        }
    }
}

impl Launch {
    /// Start the root with `stdio`; returns the control once it runs.
    pub(crate) fn start(
        self,
        request: &StartRequest,
        stdio: Stdio3,
        generation: u64,
    ) -> Result<(Child, Control), (Child, io::Error)> {
        let Launch {
            child,
            socket,
            notes,
        } = self;
        let command = Command::Start {
            program: request.program.as_os_str().as_bytes().to_vec(),
            args: request.args.iter().map(|a| a.as_bytes().to_vec()).collect(),
            cwd: request.cwd.as_os_str().as_bytes().to_vec(),
            env: request
                .env
                .iter()
                .map(|(k, v)| (k.as_bytes().to_vec(), v.as_bytes().to_vec()))
                .collect(),
        };
        let fds = [
            stdio.stdin.as_fd(),
            stdio.stdout.as_fd(),
            stdio.stderr.as_fd(),
        ];
        if let Err(err) = send(&socket, &command, &fds) {
            return Err((child, err));
        }
        // Our copies of the tree's ends close now: the readers see end of
        // file once the tree is gone.
        drop(stdio);
        let root = match recv_within(&socket, ACK_WITHIN) {
            Ok(Reply::Started { pid, start }) => (pid, start),
            Ok(Reply::StartFailed { message }) => {
                return Err((child, start_error(&message)));
            }
            Ok(other) => {
                return Err((
                    child,
                    io::Error::other(format!("unexpected supervisor reply {other:?}")),
                ));
            }
            Err(err) => return Err((child, err)),
        };
        let supervisor_pid = child.id();
        Ok((
            child,
            Control {
                socket,
                generation: Mutex::new(generation),
                next_seq: Mutex::new(1),
                inner: Mutex::new(Inner::default()),
                changed: Condvar::new(),
                notes,
                root,
                supervisor_pid,
                on_hang: Mutex::new(None),
            },
        ))
    }
}

/// The supervisor's spawn error as an `io::Error` of the same kind where
/// it can be told (a missing program reads "No such file or directory").
fn start_error(message: &str) -> io::Error {
    let kind = if message.contains("No such file or directory") {
        io::ErrorKind::NotFound
    } else if message.contains("Permission denied") {
        io::ErrorKind::PermissionDenied
    } else {
        io::ErrorKind::Other
    };
    io::Error::new(kind, message.to_owned())
}

impl Control {
    /// Start the reader: replies, the root's exit, health deadlines.
    pub(crate) fn run_reader(self: &Arc<Self>, on_hang: Box<dyn Fn() + Send>) {
        *crate::lock(&self.on_hang) = Some(on_hang);
        let weak: Weak<Control> = Arc::downgrade(self);
        let socket = match self.socket.try_clone() {
            Ok(s) => s,
            Err(err) => {
                self.fail(format!("could not read from the supervisor: {err}"));
                return;
            }
        };
        let _ = socket.set_read_timeout(Some(Duration::from_millis(250)));
        crate::spawn_thread("proc-supervisor-reader", move || {
            loop {
                let Some(control) = weak.upgrade() else {
                    return;
                };
                match wire::recv(&socket) {
                    Ok(Some((body, fds))) => {
                        if !fds.is_empty() {
                            control.fail("the supervisor sent descriptors".into());
                            return;
                        }
                        match Reply::decode(&body) {
                            Ok(reply) => {
                                if control.take(reply) {
                                    return;
                                }
                            }
                            Err(err) => {
                                control.fail(err.to_string());
                                return;
                            }
                        }
                    }
                    Ok(None) => {
                        control.closed();
                        return;
                    }
                    Err(err)
                        if matches!(
                            err.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                        ) =>
                    {
                        if control.overdue() {
                            control.hung();
                        }
                    }
                    Err(err) => {
                        control.fail(format!("supervisor connection: {err}"));
                        control.hung();
                        return;
                    }
                }
            }
        });
    }

    /// Record one reply; `true` when the supervisor has finished.
    fn take(&self, reply: Reply) -> bool {
        let mut inner = crate::lock(&self.inner);
        let done = match &reply {
            Reply::Ack { seq, .. } | Reply::Refused { seq, .. } => {
                if let Some(slot) = inner.outstanding.get_mut(seq) {
                    slot.1 = Some(reply.clone());
                }
                false
            }
            Reply::RootExited { code, signal } => {
                inner.root_status = Some((*code, *signal));
                false
            }
            Reply::Cleaned { residual } => {
                inner.residual = Some(residual.clone());
                true
            }
            Reply::Ready { .. } | Reply::Started { .. } | Reply::StartFailed { .. } => {
                inner.failed = Some("unexpected supervisor reply".into());
                true
            }
        };
        self.changed.notify_all();
        done
    }

    fn fail(&self, why: String) {
        let mut inner = crate::lock(&self.inner);
        inner.failed.get_or_insert(why);
        self.changed.notify_all();
    }

    fn closed(&self) {
        let mut inner = crate::lock(&self.inner);
        if inner.residual.is_none() {
            inner
                .failed
                .get_or_insert_with(|| "the supervisor ended without finishing cleanup".into());
        }
        self.changed.notify_all();
    }

    /// An acknowledgement or a cleanup is past its deadline.
    fn overdue(&self) -> bool {
        let inner = crate::lock(&self.inner);
        let now = Instant::now();
        inner
            .outstanding
            .values()
            .any(|(deadline, reply)| reply.is_none() && now >= *deadline)
            || (inner.residual.is_none() && inner.stopping_until.is_some_and(|t| now >= t))
    }

    fn hung(&self) {
        self.fail("the supervisor stopped answering".into());
        if let Some(kill) = crate::lock(&self.on_hang).as_ref() {
            kill();
        }
    }

    fn next_seq(&self) -> u64 {
        let mut seq = crate::lock(&self.next_seq);
        *seq += 1;
        *seq
    }

    /// Send `command` (built from a fresh sequence number) with an
    /// acknowledgement deadline. Refused past [`MAX_OUTSTANDING`].
    fn request(&self, build: impl FnOnce(u64) -> Command) -> io::Result<u64> {
        let seq = self.next_seq();
        {
            let mut inner = crate::lock(&self.inner);
            inner.outstanding.retain(|_, (_, reply)| reply.is_none());
            if inner.outstanding.len() >= MAX_OUTSTANDING {
                return Err(io::Error::other("too many supervisor requests outstanding"));
            }
            inner
                .outstanding
                .insert(seq, (Instant::now() + ACK_WITHIN, None));
        }
        let command = build(seq);
        if let Err(err) = send(&self.socket, &command, &[]) {
            crate::lock(&self.inner).outstanding.remove(&seq);
            return Err(err);
        }
        Ok(seq)
    }

    /// Ask the supervisor to remove the tree (polite signal, `grace`, then
    /// kill). Does not wait.
    pub(crate) fn terminate(&self, grace: Duration) -> io::Result<()> {
        {
            let inner = crate::lock(&self.inner);
            if inner.residual.is_some() {
                return Ok(());
            }
        }
        let generation = *crate::lock(&self.generation);
        let grace_ms = u32::try_from(grace.as_millis()).unwrap_or(u32::MAX);
        self.request(|seq| Command::Terminate {
            seq,
            generation,
            grace_ms,
        })?;
        let mut inner = crate::lock(&self.inner);
        let until = Instant::now() + ACK_WITHIN + grace + CLEANUP_WITHIN;
        inner.stopping_until = Some(inner.stopping_until.map_or(until, |t| t.min(until)));
        Ok(())
    }

    /// Takeover steps 3 and 4: the tree is the person's from the next
    /// generation. Waits up to [`ACK_WITHIN`] for the acknowledgement and
    /// returns the limits that remain.
    pub(crate) fn transfer(&self) -> Result<Vec<String>, String> {
        let mut generation = crate::lock(&self.generation);
        let next = *generation + 1;
        let seq = self
            .request(|seq| Command::Transfer {
                seq,
                generation: next,
            })
            .map_err(|e| e.to_string())?;
        let deadline = Instant::now() + ACK_WITHIN;
        let mut inner = crate::lock(&self.inner);
        loop {
            if let Some((_, Some(reply))) = inner.outstanding.get(&seq) {
                let reply = reply.clone();
                inner.outstanding.remove(&seq);
                return match reply {
                    Reply::Ack { remaining, .. } => {
                        *generation = next;
                        Ok(remaining)
                    }
                    Reply::Refused { why, .. } => Err(why),
                    _ => Err("unexpected reply".into()),
                };
            }
            if let Some(why) = &inner.failed {
                return Err(why.clone());
            }
            if inner.residual.is_some() {
                return Err("the tree had already been removed".into());
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("the supervisor did not acknowledge the transfer within 2 s".into());
            }
            inner = self
                .changed
                .wait_timeout(inner, left)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }

    /// The root's exit (code, signal), once reported.
    pub(crate) fn root_status(&self) -> Option<(Option<i32>, Option<i32>)> {
        crate::lock(&self.inner).root_status
    }

    /// Processes cleanup could not confirm gone, once it finished; `None`
    /// before.
    pub(crate) fn residual(&self) -> Option<Vec<(u32, u64)>> {
        crate::lock(&self.inner).residual.clone()
    }

    pub(crate) fn failure(&self) -> Option<String> {
        crate::lock(&self.inner).failed.clone()
    }
}

/// Wait-status encoding for an exit code or signal (what
/// `ExitStatusExt::from_raw` takes).
pub(crate) fn raw_status(code: Option<i32>, signal: Option<i32>) -> Option<i32> {
    match (code, signal) {
        (Some(code), _) => Some((code & 0xff) << 8),
        (None, Some(signal)) => Some(signal & 0x7f),
        _ => None,
    }
}
