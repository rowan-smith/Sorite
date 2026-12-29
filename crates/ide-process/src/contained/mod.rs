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

#[cfg(target_os = "linux")]
pub mod cgroup;
#[cfg(target_os = "linux")]
pub(crate) mod descriptors;
pub mod protocol;
pub mod residual;
pub mod supervisor;
pub mod usage;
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

pub use crate::budget::Limits;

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
    pub gives_way: bool,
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
    /// The reader has taken its last message: what it recorded is final.
    settled: bool,
}

/// Grace before a tree over its budget is killed.
const LIMIT_GRACE: Duration = Duration::from_millis(500);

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
    /// The verified workload cgroup and its inode (Linux).
    cgroup: Option<(PathBuf, u64)>,
    /// The tree's share of the agent budget, returned when the tree ends.
    reservation: Mutex<Option<crate::budget::Reservation>>,
    transferred: Mutex<bool>,
    /// Called (from the reader thread) when the supervisor must be killed
    /// because it stopped answering.
    on_hang: Mutex<Option<Box<dyn Fn() + Send>>>,
    /// The tree's id (its pool entry and cgroup scope name).
    tree: String,
    /// Why the tree was stopped for going over its budget.
    limit: Mutex<Option<String>>,
    /// The tree's residual record, while one is kept.
    record: Mutex<Option<residual::Record>>,
    /// Sorite removed the tree through its cgroup and saw it empty.
    kernel_cleaned: Mutex<bool>,
    /// Keeps the spawner thread (and so the supervisor's parent-death
    /// signal) alive while the supervisor may run; returned once it was
    /// reaped ([`Control::release`]).
    lease: Mutex<Option<Lease>>,
}

impl Drop for Control {
    fn drop(&mut self) {
        self.release();
    }
}

impl std::fmt::Debug for Control {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Control")
            .field("root", &self.root)
            .field("notes", &self.notes)
            .finish()
    }
}

/// Spawns supervisors from one thread: Linux delivers the parent-death
/// signal when the *thread* that started a child exits, so the thread
/// lives while any supervisor it started may still run, and ends once
/// none has for a while (30 s; AI off leaves no thread behind).
type SpawnRequest = (Spawn, mpsc::Sender<io::Result<(Child, Lease)>>);

/// How long the spawner thread stays after its last supervisor
/// (milliseconds; 30 s unless a test shortens it).
static SPAWNER_IDLE_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(30_000);

/// Tests: how long the spawner thread stays after its last supervisor.
pub fn set_spawner_idle(idle: Duration) {
    SPAWNER_IDLE_MS.store(
        u64::try_from(idle.as_millis()).unwrap_or(u64::MAX),
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// Supervisors started and not yet released (their `Lease` is alive).
static LIVE_SUPERVISORS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Held for as long as a supervisor may run: until its process was
/// reaped (it lives in [`Control`], or the failed launch that waited for
/// it). The spawner thread does not end while one is held.
#[derive(Debug)]
pub(crate) struct Lease(());

impl Drop for Lease {
    fn drop(&mut self) {
        LIVE_SUPERVISORS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

fn spawner_slot() -> &'static Mutex<Option<mpsc::Sender<SpawnRequest>>> {
    static SLOT: OnceLock<Mutex<Option<mpsc::Sender<SpawnRequest>>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

fn start_spawner() -> mpsc::Sender<SpawnRequest> {
    use std::sync::atomic::Ordering;
    let (tx, rx) = mpsc::channel::<SpawnRequest>();
    crate::spawn_thread("proc-supervisor-spawner", move || {
        let serve = |(mut command, reply): SpawnRequest| {
            let started = crate::spawn_retrying_busy(&mut command).map(|child| {
                LIVE_SUPERVISORS.fetch_add(1, Ordering::SeqCst);
                (child, Lease(()))
            });
            let _ = reply.send(started);
        };
        loop {
            match rx.recv_timeout(Duration::from_millis(
                SPAWNER_IDLE_MS.load(Ordering::Relaxed),
            )) {
                Ok(request) => serve(request),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    // Requests are sent under the slot's lock, so with it
                    // held an empty channel stays empty until the slot is
                    // cleared.
                    let mut slot = crate::lock(spawner_slot());
                    match rx.try_recv() {
                        Ok(request) => {
                            drop(slot);
                            serve(request);
                        }
                        Err(_) if LIVE_SUPERVISORS.load(Ordering::SeqCst) == 0 => {
                            *slot = None;
                            return;
                        }
                        Err(_) => {}
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    tx
}

fn spawn_on_spawner(command: Spawn) -> io::Result<(Child, Lease)> {
    let (tx, rx) = mpsc::channel();
    {
        let mut slot = crate::lock(spawner_slot());
        let sender = slot.get_or_insert_with(start_spawner);
        sender
            .send((command, tx))
            .map_err(|_| io::Error::other("the supervisor spawner is gone"))?;
    }
    rx.recv()
        .map_err(|_| io::Error::other("the supervisor spawner is gone"))?
}

/// Whether the spawner thread is running (tests: AI off leaves none).
pub fn spawner_running() -> bool {
    crate::lock(spawner_slot()).is_some()
}

fn send(socket: &UnixStream, command: &Command, fds: &[BorrowedFd<'_>]) -> io::Result<()> {
    let frame = command
        .encode()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "request too large"))?;
    wire::send(socket, &frame, fds)
}

/// Set how long a read waits. macOS refuses this (EINVAL) once the peer has
/// closed, as a supervisor does after a failed start and after a program
/// that ended at once. What it said is still there to read, and a read then
/// never waits, so nothing is lost without the limit.
fn read_within(socket: &UnixStream, within: Option<Duration>) -> io::Result<()> {
    match socket.set_read_timeout(within) {
        Err(err) if cfg!(target_os = "macos") && err.kind() == io::ErrorKind::InvalidInput => {
            Ok(())
        }
        other => other,
    }
}

fn recv_within(socket: &UnixStream, within: Duration) -> io::Result<Reply> {
    read_within(socket, Some(within))?;
    let result = wire::recv(socket);
    read_within(socket, None)?;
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
    lease: Lease,
    tree: String,
    pub child: Child,
    socket: UnixStream,
    notes: Vec<String>,
    cgroup: Option<(PathBuf, u64)>,
}

/// `systemd-run` from the fixed system folders (never from `PATH`) when a
/// systemd user manager can be reached and the unified cgroup hierarchy is
/// mounted (Linux); `None` otherwise.
fn systemd_scope() -> Option<(PathBuf, Vec<(OsString, OsString)>)> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    if !std::path::Path::new("/sys/fs/cgroup/cgroup.controllers").exists() {
        return None;
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let dir = PathBuf::from(&runtime);
    if !dir.is_absolute() || !(dir.join("bus").exists() || dir.join("systemd/private").exists()) {
        return None;
    }
    let tool = ["/usr/bin/systemd-run", "/bin/systemd-run"]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())?;
    let mut env = vec![(OsString::from("XDG_RUNTIME_DIR"), runtime)];
    if let Some(bus) = std::env::var_os("DBUS_SESSION_BUS_ADDRESS") {
        env.push(("DBUS_SESSION_BUS_ADDRESS".into(), bus));
    }
    Some((tool, env))
}

/// Start a supervisor for tree `tree` with `limits` and wait for it to be
/// ready. On Linux with a systemd user manager it starts in a scope of its
/// own (`systemd-run --scope` replaces itself with the supervisor, so the
/// supervisor stays Sorite's child); if that fails it starts without one
/// and says so.
pub(crate) fn launch(
    tree: &str,
    generation: u64,
    limits: &Limits,
    sample: Duration,
) -> io::Result<Launch> {
    let sample_ms = u32::try_from(sample.as_millis()).unwrap_or(u32::MAX);
    let program = supervisor_program().ok_or_else(|| {
        io::Error::other("process containment is not available (no supervisor program)")
    })?;
    if let Some((tool, env)) = systemd_scope() {
        let scope = cgroup_scope_unit(tree);
        let mut args: Vec<OsString> = [
            "--user",
            "--scope",
            "--quiet",
            "--collect",
            "--slice=sorite-agents.slice",
            "--property=Delegate=yes",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        args.push(format!("--unit={scope}").into());
        args.push("--".into());
        args.push(program.program.clone().into_os_string());
        args.extend(program.args.iter().cloned());
        match launch_with(
            &tool,
            &args,
            &env,
            tree,
            generation,
            (limits, sample_ms),
            true,
        ) {
            Ok(launch) => return Ok(launch),
            Err(err) => {
                let mut launch = launch_with(
                    &program.program,
                    &program.args,
                    &[],
                    tree,
                    generation,
                    (limits, sample_ms),
                    false,
                )?;
                launch.notes.retain(|n| !n.starts_with("kernel limits:"));
                launch.notes.push(format!(
                    "kernel limits: unavailable (systemd-run failed: {err}; limits are monitored)"
                ));
                return Ok(launch);
            }
        }
    }
    launch_with(
        &program.program,
        &program.args,
        &[],
        tree,
        generation,
        (limits, sample_ms),
        false,
    )
}

/// The systemd unit name of tree `tree`'s scope (without `.scope`).
fn cgroup_scope_unit(tree: &str) -> String {
    format!("sorite-agent-{tree}")
}

fn launch_with(
    program: &std::path::Path,
    args: &[OsString],
    env: &[(OsString, OsString)],
    tree: &str,
    generation: u64,
    (limits, sample_ms): (&Limits, u32),
    scope: bool,
) -> io::Result<Launch> {
    // `std` creates the pair close-on-exec: no other child of Sorite holds
    // either end and delays the supervisor's end of file.
    let (ours, theirs) = UnixStream::pair()?;
    let mut command = Spawn::new(program);
    command
        .args(args)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::from(OwnedFd::from(theirs)))
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::platform::prepare(&mut command);
    let (mut child, lease) = spawn_on_spawner(command)?;
    let ready = (|| {
        send(
            &ours,
            &Command::Hello {
                version: VERSION,
                parent_pid: std::process::id(),
                parent_start: own_start(),
                tree: tree.to_owned(),
                generation,
                memory_bytes: limits.memory_bytes.unwrap_or(0),
                processes: limits.processes.unwrap_or(0),
                cpu_millicores: limits.cpu_millicores.unwrap_or(0),
                scope,
                sample_ms,
            },
            &[],
        )?;
        match recv_within(&ours, ACK_WITHIN)? {
            Reply::Ready {
                version,
                notes,
                cgroup,
                cgroup_inode,
                ..
            } if version == VERSION => Ok((
                notes,
                (!cgroup.is_empty()).then(|| (PathBuf::from(cgroup), cgroup_inode)),
            )),
            Reply::Ready { .. } => Err(io::Error::other("supervisor protocol version")),
            other => Err(io::Error::other(format!(
                "unexpected supervisor reply {other:?}"
            ))),
        }
    })();
    match ready {
        Ok((notes, cgroup)) => Ok(Launch {
            lease,
            tree: tree.to_owned(),
            child,
            socket: ours,
            notes,
            cgroup,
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
            lease,
            tree,
            child,
            socket,
            notes,
            cgroup,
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
            gives_way: request.gives_way,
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
                cgroup,
                reservation: Mutex::new(None),
                transferred: Mutex::new(false),
                on_hang: Mutex::new(None),
                tree,
                limit: Mutex::new(None),
                record: Mutex::new(None),
                kernel_cleaned: Mutex::new(false),
                lease: Mutex::new(Some(lease)),
            },
        ))
    }
}

/// The supervisor's report of a failed start: the error's kind as a tag,
/// then its text, so the kind survives whatever the platform's wording.
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) fn start_failure_message(err: &io::Error) -> String {
    let tag = match err.kind() {
        io::ErrorKind::NotFound => "not-found",
        io::ErrorKind::PermissionDenied => "denied",
        _ => "other",
    };
    format!("[{tag}] {err}")
}

/// The supervisor's spawn error as an `io::Error` of the same kind.
fn start_error(message: &str) -> io::Error {
    let (kind, text) = if let Some(rest) = message.strip_prefix("[not-found] ") {
        (io::ErrorKind::NotFound, rest)
    } else if let Some(rest) = message.strip_prefix("[denied] ") {
        (io::ErrorKind::PermissionDenied, rest)
    } else {
        (
            io::ErrorKind::Other,
            message.strip_prefix("[other] ").unwrap_or(message),
        )
    };
    io::Error::new(kind, text.to_owned())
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
            Self::read_replies(&weak, &socket);
            if let Some(control) = weak.upgrade() {
                crate::lock(&control.inner).settled = true;
                control.changed.notify_all();
            }
        });
    }

    fn read_replies(weak: &Weak<Control>, socket: &UnixStream) {
        loop {
            let Some(control) = weak.upgrade() else {
                return;
            };
            match wire::recv(socket) {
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
    }

    /// Wait (bounded) until the reader has taken the supervisor's last
    /// message. The supervisor process can be reaped before its final
    /// replies are read, so the monitor waits here before it reads the
    /// root's status and the cleanup result.
    pub(crate) fn wait_settled(&self, within: Duration) {
        let deadline = Instant::now() + within;
        let mut inner = crate::lock(&self.inner);
        while !inner.settled {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                inner
                    .failed
                    .get_or_insert_with(|| "the supervisor's last replies did not arrive".into());
                return;
            }
            inner = self
                .changed
                .wait_timeout(inner, left)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }

    /// Record one reply; `true` when the supervisor has finished.
    fn take(&self, reply: Reply) -> bool {
        if let Reply::Usage {
            memory_bytes,
            processes,
            cpu_usec,
        } = reply
        {
            let usage = crate::budget::Usage {
                memory_bytes,
                processes,
                cpu_usec,
            };
            let pool = crate::lock(&self.reservation)
                .as_ref()
                .map(|r| Arc::clone(r.pool()));
            if let Some(pool) = pool {
                pool.observe(&self.tree, usage);
            }
            return false;
        }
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
            Reply::Usage { .. } => false,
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
        if !*crate::lock(&self.transferred) {
            let _ = self.set_record(residual::State::Cleaning, generation);
        }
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
        // Persisted before the request: a crash from here on is an
        // interrupted takeover, which recovery never kills.
        self.set_record(residual::State::Transferring, next)
            .map_err(|e| format!("could not record the takeover: {e}"))?;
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
                        *crate::lock(&self.transferred) = true;
                        let _ = self.set_record(residual::State::Transferred, next);
                        // A person's tree no longer counts against the
                        // agent budget.
                        if let Some(r) = crate::lock(&self.reservation).take() {
                            r.pool().untrack(&self.tree, false);
                        }
                        Ok(remaining)
                    }
                    Reply::Refused { why, .. } => {
                        let _ = self.set_record(residual::State::Agent, *generation);
                        Err(why)
                    }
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

    /// Keep a residual record for the tree in `dir`.
    pub(crate) fn record(&self, dir: &std::path::Path) -> io::Result<()> {
        let fields = residual::Fields {
            tree: self.tree.clone(),
            state: residual::State::Agent,
            generation: *crate::lock(&self.generation),
            supervisor: (
                self.supervisor_pid,
                supervisor::start_time(self.supervisor_pid).unwrap_or(0),
            ),
            root: self.root,
            cgroup: self.cgroup.clone(),
        };
        *crate::lock(&self.record) = Some(residual::Record::create(dir, fields)?);
        Ok(())
    }

    fn set_record(&self, state: residual::State, generation: u64) -> io::Result<()> {
        match crate::lock(&self.record).as_mut() {
            Some(r) => r.set(state, generation),
            None => Ok(()),
        }
    }

    /// Hold `reservation` for the tree and count the tree against it:
    /// going over the holder's share stops the tree (monitored).
    pub(crate) fn hold(self: &Arc<Self>, reservation: crate::budget::Reservation) {
        let weak = Arc::downgrade(self);
        let stop: crate::budget::Stop = Arc::new(move |why: String| {
            if let Some(control) = weak.upgrade() {
                control.exceeded(why);
            }
        });
        reservation
            .pool()
            .track(reservation.holder(), &self.tree, stop);
        *crate::lock(&self.reservation) = Some(reservation);
    }

    /// The holder went over its share: stop the tree, once.
    fn exceeded(&self, why: String) {
        {
            let mut limit = crate::lock(&self.limit);
            if limit.is_some() || *crate::lock(&self.transferred) {
                return;
            }
            log::warn!("agent process tree {}: {why}", self.tree);
            *limit = Some(why);
        }
        let _ = self.terminate(LIMIT_GRACE);
    }

    /// Why the tree was stopped for its budget, if it was.
    pub(crate) fn limit_exceeded(&self) -> Option<String> {
        crate::lock(&self.limit).clone()
    }

    /// The tree ended: its share returns to the pool (its CPU time stays
    /// spent for the holder while the holder has other trees).
    pub(crate) fn release(&self) {
        // Called once the supervisor process was reaped.
        crate::lock(&self.lease).take();
        if let Some(r) = crate::lock(&self.reservation).take() {
            r.pool().untrack(&self.tree, true);
        }
        // The record goes once nothing can be left: cleanup confirmed every
        // process gone, or the tree was the person's. Otherwise it stays
        // (its lock released with this Sorite) for the next recovery.
        let settled = *crate::lock(&self.transferred)
            || matches!(crate::lock(&self.inner).residual.as_deref(), Some([]))
            || *crate::lock(&self.kernel_cleaned);
        if let Some(record) = crate::lock(&self.record).take()
            && settled
        {
            record.finish();
        }
    }

    /// The supervisor ended without finishing cleanup of an agent tree:
    /// remove the tree through its verified cgroup, independent of the
    /// supervisor (Linux). Refused for a tree handed to the person and
    /// for a cgroup that is no longer the one recorded. Returns what
    /// happened, for the log and the residual report.
    pub(crate) fn kernel_cleanup(&self) -> Option<String> {
        if crate::lock(&self.inner).residual.is_some() || *crate::lock(&self.transferred) {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            let (workload, inode) = self.cgroup.clone()?;
            let base = workload.parent()?.to_path_buf();
            let cg = cgroup::Cgroup {
                supervisor: base.join("supervisor"),
                base,
                workload,
                inode,
            };
            let result = cg.kill().and_then(|()| {
                let until = Instant::now() + CLEANUP_WITHIN;
                while Instant::now() < until {
                    if cg.empty() {
                        return Ok(());
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err("the cgroup did not empty".into())
            });
            if result.is_ok() {
                *crate::lock(&self.kernel_cleaned) = true;
            }
            Some(match result {
                Ok(()) => "the tree was removed through its cgroup".into(),
                Err(why) => format!("kernel cleanup failed: {why}"),
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A program that ended at once was reported as "failed to start:
    /// Invalid argument" on macOS, when the supervisor had already closed.
    #[test]
    fn a_supervisor_that_has_already_ended_is_still_heard() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let said = [
            Reply::Started { pid: 7, start: 9 },
            Reply::RootExited {
                code: Some(0),
                signal: None,
            },
        ];
        for reply in &said {
            wire::send(&theirs, &reply.encode().unwrap(), &[]).unwrap();
        }
        drop(theirs);
        for reply in said {
            assert_eq!(recv_within(&ours, ACK_WITHIN).unwrap(), reply);
        }
        let ended = recv_within(&ours, ACK_WITHIN).unwrap_err();
        assert!(ended.to_string().contains("closed the connection"));
    }
}
