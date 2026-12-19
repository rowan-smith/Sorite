//! The supervisor process (ADR 0102 sections 1 to 3): one per agent-held
//! tree, started by Sorite as `sorite --process-supervisor` (or a test
//! binary calling [`main`]). It starts the tree's root with descriptors
//! Sorite sent, and removes the tree when told to, when the root exits,
//! when Sorite dies or when it is signalled.
//!
//! Single-threaded: one `poll` loop over the control socket and two
//! self-pipes (stop signals, child exits). Signals only write a byte
//! (`signal-hook`'s safe pipe registration); the loop does the work.
//!
//! Safety of signals: every process it signals by id is its own child and
//! not yet reaped (so the id cannot have been reused), or the root's
//! process group while the root is unreaped (so the group id is still the
//! root's). Nothing is signalled by an id read from anywhere else.

use std::ffi::OsStr;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command as Spawn, Stdio};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, poll};
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, WaitOptions};

use super::protocol::{Command, Reply, VERSION};
use super::wire;

/// How long the first message may take.
const HELLO_WITHIN: Duration = Duration::from_secs(2);
/// Iterative cleanup bound (ADR 0102 section 2).
#[cfg(target_os = "linux")]
const CLEANUP_ROUNDS: usize = 50;
const CLEANUP_WITHIN: Duration = Duration::from_secs(5);
/// Grace when Sorite is gone or the supervisor is signalled.
const ORPHAN_GRACE: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Agent-held: removed whenever Sorite or the supervisor goes away.
    Agent,
    /// Handed to the person: left running when Sorite goes away, like the
    /// person's other trees.
    Released,
}

struct Root {
    pid: Pid,
    /// The root was reaped: its id and group id are no longer ours.
    reaped: bool,
}

struct State {
    socket: UnixStream,
    stop_rx: UnixStream,
    child_rx: UnixStream,
    generation: u64,
    mode: Mode,
    root: Option<Root>,
    /// Soft `RLIMIT_CORE` before the supervisor lowered it, restored on
    /// transfer.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    core_soft: Option<u64>,
    notes: Vec<String>,
    /// The tree's verified cgroups (Linux, in a delegated scope).
    #[cfg(target_os = "linux")]
    cgroup: Option<super::cgroup::Cgroup>,
    /// How often to report usage (`None`: never) and when next.
    sample: Option<Duration>,
    next_sample: Instant,
}

/// Where the cgroup v2 hierarchy is mounted.
#[cfg(target_os = "linux")]
const CGROUP_ROOT: &str = "/sys/fs/cgroup";

/// The supervisor's entry point: stdin is its end of the control socket.
/// Returns the process exit code.
pub fn main() -> i32 {
    match run() {
        Ok(()) => 0,
        Err(err) => {
            // Stdout and stderr are /dev/null; nothing else to tell.
            let _ = err;
            1
        }
    }
}

fn run() -> io::Result<()> {
    // The socket moves to a new close-on-exec descriptor and stdin becomes
    // /dev/null, so nothing the supervisor starts can inherit the socket.
    let socket: OwnedFd = rustix::io::fcntl_dupfd_cloexec(io::stdin().as_fd(), 3)?;
    let null = std::fs::File::open("/dev/null")?;
    rustix::stdio::dup2_stdin(&null)?;
    let socket = UnixStream::from(socket);

    #[cfg(target_os = "linux")]
    {
        // Orphans of the tree are reparented here instead of to init, so
        // cleanup finds them; and Sorite's death is a signal, caught below.
        rustix::process::set_child_subreaper(Some(rustix::process::getpid()))?;
        rustix::process::set_parent_process_death_signal(Some(Signal::TERM))?;
    }

    let (stop_rx, stop_tx) = UnixStream::pair()?;
    let (child_rx, child_tx) = UnixStream::pair()?;
    stop_rx.set_nonblocking(true)?;
    child_rx.set_nonblocking(true)?;
    stop_tx.set_nonblocking(true)?;
    child_tx.set_nonblocking(true)?;
    let stop_tx2 = stop_tx.try_clone()?;
    let stop_tx3 = stop_tx.try_clone()?;
    signal_hook::low_level::pipe::register(signal_hook::consts::SIGTERM, stop_tx)?;
    signal_hook::low_level::pipe::register(signal_hook::consts::SIGINT, stop_tx2)?;
    signal_hook::low_level::pipe::register(signal_hook::consts::SIGHUP, stop_tx3)?;
    signal_hook::low_level::pipe::register(signal_hook::consts::SIGCHLD, child_tx)?;

    let mut state = State {
        socket,
        stop_rx,
        child_rx,
        generation: 0,
        mode: Mode::Agent,
        root: None,
        core_soft: None,
        notes: Vec::new(),
        #[cfg(target_os = "linux")]
        cgroup: None,
        sample: None,
        next_sample: Instant::now(),
    };

    // Hello, within a bound; then check the parent is still the one that
    // started us (it may have died before the death signal was armed).
    if !wait_readable(&state.socket, HELLO_WITHIN)? {
        return Err(io::Error::other("no hello"));
    }
    let Some((body, fds)) = wire::recv(&state.socket)? else {
        return Err(io::Error::other("closed before hello"));
    };
    drop(fds);
    let Command::Hello {
        version,
        parent_pid,
        parent_start,
        tree,
        generation,
        memory_bytes,
        processes,
        cpu_millicores,
        scope,
        sample_ms,
    } = Command::decode(&body).map_err(io::Error::other)?
    else {
        return Err(io::Error::other("first message was not hello"));
    };
    if version != VERSION {
        return Err(io::Error::other("protocol version"));
    }
    let parent = rustix::process::getppid().map_or(0, |p| p.as_raw_nonzero().get() as u32);
    if parent != parent_pid || (parent_start != 0 && start_time(parent) != Some(parent_start)) {
        return Err(io::Error::other(
            "the parent is not the one that started us",
        ));
    }
    state.generation = generation;
    // At least 100 ms apart: sampling walks the tree.
    state.sample = (sample_ms > 0).then(|| Duration::from_millis(u64::from(sample_ms.max(100))));
    state.notes.extend(core_dumps_off(&mut state.core_soft));
    let limits = super::Limits {
        memory_bytes: (memory_bytes > 0).then_some(memory_bytes),
        processes: (processes > 0).then_some(processes),
        cpu_millicores: (cpu_millicores > 0).then_some(cpu_millicores),
    };
    let (cgroup, cgroup_inode) = set_up_cgroup(&mut state, &tree, scope, &limits);
    reply(
        &state.socket,
        &Reply::Ready {
            version: VERSION,
            pid: std::process::id(),
            notes: state.notes.clone(),
            cgroup,
            cgroup_inode,
        },
    )?;
    event_loop(&mut state)
}

/// Set up the tree's cgroups when Sorite started us in a scope (Linux);
/// otherwise, or when verification fails, say that kernel limits are
/// unavailable and why. Returns the workload path and inode for Sorite.
fn set_up_cgroup(
    state: &mut State,
    tree: &str,
    scope: bool,
    limits: &super::Limits,
) -> (String, u64) {
    #[cfg(target_os = "linux")]
    {
        if !scope {
            state.notes.push(
                "kernel limits: unavailable (no systemd user session; limits are monitored)".into(),
            );
            return (String::new(), 0);
        }
        let own = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
        match super::cgroup::setup(
            std::path::Path::new(CGROUP_ROOT),
            &own,
            tree,
            std::process::id(),
            limits,
        ) {
            Ok((cgroup, setup)) => {
                state.notes.extend(setup.notes);
                let out = (cgroup.workload.display().to_string(), cgroup.inode);
                state.cgroup = Some(cgroup);
                out
            }
            Err(why) => {
                state.notes.push(format!(
                    "kernel limits: unavailable ({why}; limits are monitored)"
                ));
                (String::new(), 0)
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (tree, scope, limits);
        state
            .notes
            .push("kernel limits: unavailable on this system (limits are monitored)".into());
        (String::new(), 0)
    }
}

fn reply(socket: &UnixStream, r: &Reply) -> io::Result<()> {
    let frame = r
        .encode()
        .ok_or_else(|| io::Error::other("reply too large"))?;
    wire::send(socket, &frame, &[])
}

fn wait_readable(socket: &UnixStream, within: Duration) -> io::Result<bool> {
    let timeout = rustix::time::Timespec {
        tv_sec: within.as_secs() as _,
        tv_nsec: within.subsec_nanos() as _,
    };
    let mut fds = [PollFd::new(socket, PollFlags::IN)];
    loop {
        match poll(&mut fds, Some(&timeout)) {
            Ok(n) => return Ok(n > 0),
            Err(rustix::io::Errno::INTR) => {}
            Err(err) => return Err(err.into()),
        }
    }
}

fn drain(pipe: &UnixStream) {
    use std::io::Read;
    let mut buf = [0u8; 64];
    while matches!((&*pipe).read(&mut buf), Ok(n) if n > 0) {}
}

fn event_loop(state: &mut State) -> io::Result<()> {
    loop {
        let (sock_ready, stop, child) = {
            let mut fds = [
                PollFd::new(&state.socket, PollFlags::IN),
                PollFd::new(&state.stop_rx, PollFlags::IN),
                PollFd::new(&state.child_rx, PollFlags::IN),
            ];
            let timeout = sample_due(state).map(|left| rustix::time::Timespec {
                tv_sec: left.as_secs() as _,
                tv_nsec: left.subsec_nanos() as _,
            });
            match poll(&mut fds, timeout.as_ref()) {
                Ok(_) => {}
                Err(rustix::io::Errno::INTR) => continue,
                Err(err) => return Err(err.into()),
            }
            let any = PollFlags::IN | PollFlags::HUP | PollFlags::ERR;
            (
                fds[0].revents().intersects(any),
                fds[1].revents().intersects(any),
                fds[2].revents().intersects(any),
            )
        };
        if stop {
            drain(&state.stop_rx);
            return gone(state);
        }
        if sample_due(state).is_some_and(|left| left.is_zero()) {
            send_usage(state)?;
        }
        if child {
            drain(&state.child_rx);
            if root_exited(state)? {
                return Ok(());
            }
            reap_orphans(state);
        }
        if sock_ready {
            let message = match wire::recv(&state.socket) {
                Ok(Some(m)) => m,
                // End of stream or a broken stream: Sorite is gone.
                Ok(None) | Err(_) => return gone(state),
            };
            let (body, fds) = message;
            let command = match Command::decode(&body) {
                Ok(c) => c,
                Err(_) => return gone(state),
            };
            if handle(state, command, fds)? {
                return Ok(());
            }
        }
    }
}

/// Time until the next usage report, while one is due: an agent tree
/// whose root is running. `None`: no report pending.
fn sample_due(state: &State) -> Option<Duration> {
    state.sample?;
    let running = state.root.as_ref().is_some_and(|r| !r.reaped);
    if state.mode != Mode::Agent || !running {
        return None;
    }
    Some(state.next_sample.saturating_duration_since(Instant::now()))
}

/// Take one sample and report it (best effort: monitored limits are
/// detected at the sampling interval, not enforced in between).
fn send_usage(state: &mut State) -> io::Result<()> {
    let every = state.sample.unwrap_or(Duration::from_secs(1));
    state.next_sample = Instant::now() + every;
    let usage = sample(state);
    reply(
        &state.socket,
        &Reply::Usage {
            memory_bytes: usage.memory_bytes,
            processes: usage.processes,
            cpu_usec: usage.cpu_usec,
        },
    )
}

fn sample(state: &State) -> super::usage::Usage {
    #[cfg(target_os = "linux")]
    {
        if let Some(cg) = &state.cgroup {
            return super::usage::from_cgroup(&cg.workload);
        }
        super::usage::from_proc(&tree_members(state))
    }
    #[cfg(target_os = "macos")]
    {
        match state.root.as_ref().filter(|r| !r.reaped) {
            Some(root) => super::usage::from_walk(root.pid.as_raw_nonzero().get() as u32),
            None => super::usage::Usage::default(),
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = state;
        super::usage::Usage::default()
    }
}

/// Sorite is gone, or a stop signal arrived. Returns from the loop.
fn gone(state: &mut State) -> io::Result<()> {
    match state.mode {
        Mode::Agent => {
            let residual = cleanup(state, ORPHAN_GRACE);
            let _ = reply(&state.socket, &Reply::Cleaned { residual });
        }
        Mode::Released => {}
    }
    Ok(())
}

/// One command. `Ok(true)` when the supervisor's work is done.
fn handle(state: &mut State, command: Command, fds: Vec<OwnedFd>) -> io::Result<bool> {
    match command {
        Command::Hello { .. } => Err(io::Error::other("second hello")),
        Command::Start {
            program,
            args,
            cwd,
            env,
        } => {
            if state.root.is_some() {
                return Err(io::Error::other("second start"));
            }
            match start_in_cgroup(state, &program, &args, &cwd, &env, fds) {
                Ok(pid) => {
                    let raw = pid.as_raw_nonzero().get() as u32;
                    state.root = Some(Root { pid, reaped: false });
                    state.next_sample = Instant::now() + state.sample.unwrap_or_default();
                    reply(
                        &state.socket,
                        &Reply::Started {
                            pid: raw,
                            start: start_time(raw).unwrap_or(0),
                        },
                    )?;
                    Ok(false)
                }
                Err(err) => {
                    reply(
                        &state.socket,
                        &Reply::StartFailed {
                            message: super::start_failure_message(&err),
                        },
                    )?;
                    Ok(true)
                }
            }
        }
        Command::Terminate {
            seq,
            generation,
            grace_ms,
        } => {
            if generation != state.generation {
                reply(
                    &state.socket,
                    &Reply::Refused {
                        seq,
                        why: format!(
                            "stale: generation {generation}, current {}",
                            state.generation
                        ),
                    },
                )?;
                return Ok(false);
            }
            reply(
                &state.socket,
                &Reply::Ack {
                    seq,
                    generation,
                    remaining: Vec::new(),
                },
            )?;
            let residual = cleanup(state, Duration::from_millis(u64::from(grace_ms)));
            reply(&state.socket, &Reply::Cleaned { residual })?;
            Ok(true)
        }
        Command::Transfer { seq, generation } => {
            if generation <= state.generation || state.mode != Mode::Agent {
                reply(
                    &state.socket,
                    &Reply::Refused {
                        seq,
                        why: format!(
                            "stale: generation {generation}, current {}",
                            state.generation
                        ),
                    },
                )?;
                return Ok(false);
            }
            // One step: from here on commands of older generations are
            // refused, and Sorite's death releases instead of removing.
            state.generation = generation;
            state.mode = Mode::Released;
            let remaining = lift_limits(state);
            reply(
                &state.socket,
                &Reply::Ack {
                    seq,
                    generation,
                    remaining,
                },
            )?;
            Ok(false)
        }
    }
}

/// Start the root inside the workload cgroup when there is one: the
/// supervisor moves itself there, starts the root and moves itself back,
/// then checks where both are. A misplaced root is removed and the start
/// fails.
/// Descriptors 3 and above of the process at `proc` (`/proc/self`) that
/// are open without close-on-exec: everything the supervisor opens is
/// close-on-exec, so these were inherited from Sorite, which inherited
/// them from whatever started it, and every program the supervisor
/// starts would get them. Closing a descriptor by number needs `unsafe`
/// (not registered), so the tree is refused instead (fail closed).
#[cfg(target_os = "linux")]
pub(crate) fn inherited_descriptors(proc: &std::path::Path) -> Vec<i32> {
    const O_CLOEXEC: u32 = 0o2_000_000;
    let Ok(entries) = std::fs::read_dir(proc.join("fd")) else {
        return Vec::new();
    };
    let mut leaked: Vec<i32> = entries
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
        .filter(|fd| *fd >= 3)
        .filter(|fd| {
            // The directory handle `read_dir` holds is gone by then (or
            // close-on-exec): an unreadable entry is not counted.
            std::fs::read_to_string(proc.join(format!("fdinfo/{fd}")))
                .ok()
                .and_then(|info| {
                    info.lines()
                        .find_map(|l| l.strip_prefix("flags:"))
                        .and_then(|v| u32::from_str_radix(v.trim(), 8).ok())
                })
                .is_some_and(|flags| flags & O_CLOEXEC == 0)
        })
        .collect();
    leaked.sort_unstable();
    leaked
}

fn start_in_cgroup(
    state: &mut State,
    program: &[u8],
    args: &[Vec<u8>],
    cwd: &[u8],
    env: &[(Vec<u8>, Vec<u8>)],
    fds: Vec<OwnedFd>,
) -> io::Result<Pid> {
    #[cfg(target_os = "linux")]
    {
        let leaked = inherited_descriptors(std::path::Path::new("/proc/self"));
        if !leaked.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "{} open descriptor(s) without close-on-exec ({}) that Sorite inherited \
                     from whatever started it would reach the agent's processes; start \
                     Sorite without them",
                    leaked.len(),
                    leaked
                        .iter()
                        .map(i32::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(cg) = state.cgroup.clone() {
        let me = std::process::id();
        cg.enter_workload(me).map_err(io::Error::other)?;
        let started = start(program, args, cwd, env, fds);
        let left = cg.leave_workload(me);
        let root = std::path::Path::new(CGROUP_ROOT);
        let own = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
        let pid = started?;
        let raw = pid.as_raw_nonzero().get() as u32;
        let root_cg = std::fs::read_to_string(format!("/proc/{raw}/cgroup")).unwrap_or_default();
        if left.is_err() || cg.holds(root, &own) || !cg.holds(root, &root_cg) {
            state.root = Some(Root { pid, reaped: false });
            let _ = cleanup(state, Duration::ZERO);
            state.root = None;
            return Err(io::Error::other(
                "the program or the supervisor is not where its cgroup should be",
            ));
        }
        return Ok(pid);
    }
    let _ = &state;
    start(program, args, cwd, env, fds)
}

fn start(
    program: &[u8],
    args: &[Vec<u8>],
    cwd: &[u8],
    env: &[(Vec<u8>, Vec<u8>)],
    fds: Vec<OwnedFd>,
) -> io::Result<Pid> {
    if fds.len() != 3 || !fds.iter().all(wire::is_pipe_or_null) {
        return Err(io::Error::other(
            "the start request needs three pipe or null descriptors",
        ));
    }
    let mut fds = fds.into_iter();
    let (stdin, stdout, stderr) = (
        fds.next().expect("three"),
        fds.next().expect("three"),
        fds.next().expect("three"),
    );
    let mut command = Spawn::new(OsStr::from_bytes(program));
    command
        .args(args.iter().map(|a| OsStr::from_bytes(a)))
        .current_dir(OsStr::from_bytes(cwd))
        .env_clear()
        .envs(
            env.iter()
                .map(|(k, v)| (OsStr::from_bytes(k), OsStr::from_bytes(v))),
        )
        .stdin(Stdio::from(stdin))
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr))
        .process_group(0);
    let child = command.spawn()?;
    // The supervisor's copies of the descriptors close with `command`.
    drop(command);
    let pid = Pid::from_child(&child);
    // The root is waited for by id (`waitid`), never through `Child`,
    // so its zombie can be kept until cleanup is done.
    std::mem::forget(child);
    Ok(pid)
}

/// Lower the soft core-dump limit for everything the supervisor starts;
/// hard limits are left alone so the soft one can be restored.
fn core_dumps_off(saved: &mut Option<u64>) -> Vec<String> {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    let now = getrlimit(Resource::Core);
    *saved = now.current;
    match setrlimit(
        Resource::Core,
        Rlimit {
            current: Some(0),
            maximum: now.maximum,
        },
    ) {
        Ok(()) => vec!["core dumps: off (soft RLIMIT_CORE 0, kernel)".into()],
        Err(err) => vec![format!("core dumps: unavailable ({err})")],
    }
}

/// Takeover: lift what the supervisor set and say what remains.
fn lift_limits(state: &mut State) -> Vec<String> {
    let mut remaining = Vec::new();
    #[cfg(target_os = "linux")]
    {
        use rustix::process::{Resource, Rlimit, getrlimit, prlimit};
        let hard = getrlimit(Resource::Core).maximum;
        let wanted = Rlimit {
            current: match (state.core_soft, hard) {
                (Some(s), Some(h)) => Some(s.min(h)),
                (s, _) => s,
            },
            maximum: hard,
        };
        let mut missed = 0usize;
        // Repeated until no new process appears (bounded): a process
        // created in between may keep the lowered soft limit.
        let mut done = std::collections::BTreeSet::new();
        for _ in 0..4 {
            let live = tree_members(state);
            let fresh: Vec<u32> = live.into_iter().filter(|p| done.insert(*p)).collect();
            if fresh.is_empty() {
                break;
            }
            for pid in fresh {
                let Some(p) = Pid::from_raw(pid as i32) else {
                    continue;
                };
                if prlimit(Some(p), Resource::Core, wanted).is_err() {
                    missed += 1;
                }
            }
        }
        if missed > 0 {
            remaining.push(format!(
                "core dumps: still off for {missed} process(es) that could not be changed"
            ));
        }
        if let Some(cg) = &state.cgroup {
            remaining.extend(cg.lift());
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = state;
        remaining.push(
            "core dumps: still off (soft RLIMIT_CORE 0); this system cannot change another process's limit"
                .into(),
        );
    }
    remaining
}

/// The root and every process whose parent is the supervisor or a member
/// (Linux, from `/proc`); the root alone elsewhere.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn tree_members(state: &State) -> Vec<u32> {
    let Some(root) = state.root.as_ref().filter(|r| !r.reaped) else {
        return Vec::new();
    };
    let root = root.pid.as_raw_nonzero().get() as u32;
    #[cfg(target_os = "linux")]
    {
        let table = proc_table();
        let me = std::process::id();
        let mut members = vec![root];
        let mut i = 0;
        while i < members.len() && members.len() < 4096 {
            let parent = members[i];
            for (pid, ppid, _) in &table {
                if *ppid == parent && !members.contains(pid) {
                    members.push(*pid);
                }
            }
            i += 1;
        }
        for (pid, ppid, _) in &table {
            if *ppid == me && !members.contains(pid) {
                members.push(*pid);
            }
        }
        members
    }
    #[cfg(not(target_os = "linux"))]
    {
        vec![root]
    }
}

/// Check the root; when it has exited, report it and finish.
fn root_exited(state: &mut State) -> io::Result<bool> {
    let Some(root) = state.root.as_ref() else {
        return Ok(false);
    };
    if root.reaped {
        return Ok(false);
    }
    let status = match rustix::process::waitid(
        WaitId::Pid(root.pid),
        WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT,
    ) {
        Ok(Some(status)) => status,
        Ok(None) => return Ok(false),
        Err(_) => return Ok(false),
    };
    let (code, signal) = (status.exit_status(), status.terminating_signal());
    reply(&state.socket, &Reply::RootExited { code, signal })?;
    let residual = match state.mode {
        // The rest of an agent tree goes with its root.
        Mode::Agent => cleanup(state, Duration::ZERO),
        // A person's tree: what is left in the root's group goes, as for
        // every other tree (ide-process platform), then the root is reaped.
        Mode::Released => {
            finish_root(state);
            Vec::new()
        }
    };
    reply(&state.socket, &Reply::Cleaned { residual })?;
    Ok(true)
}

/// Kill what is left in the root's group, then reap the root.
fn finish_root(state: &mut State) {
    let Some(root) = state.root.as_mut() else {
        return;
    };
    if root.reaped {
        return;
    }
    // The root is our unreaped child: its group id is still its own.
    let _ = rustix::process::kill_process_group(root.pid, Signal::KILL);
    let deadline = Instant::now() + CLEANUP_WITHIN;
    while Instant::now() < deadline {
        match rustix::process::waitpid(Some(root.pid), WaitOptions::NOHANG) {
            Ok(Some(_)) | Err(_) => break,
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    root.reaped = true;
}

/// Reap children that have exited, other than the root (orphans the
/// supervisor adopted as subreaper).
fn reap_orphans(state: &State) {
    #[cfg(target_os = "linux")]
    {
        let root = state
            .root
            .as_ref()
            .map(|r| r.pid.as_raw_nonzero().get() as u32);
        for pid in children() {
            if Some(pid) == root {
                continue;
            }
            if let Some(p) = Pid::from_raw(pid as i32) {
                let _ = rustix::process::waitpid(Some(p), WaitOptions::NOHANG);
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = state;
}

/// Remove the tree (ADR 0102 section 2): polite signal to the group and
/// `grace`, then kill the group, then (an agent's tree) repeatedly kill and
/// reap every child of the supervisor (orphans reparented to it) until none is left or the
/// bound is reached. Returns what is left (pid, start time).
fn cleanup(state: &mut State, grace: Duration) -> Vec<(u32, u64)> {
    if let Some(root) = state.root.as_ref().filter(|r| !r.reaped) {
        let pid = root.pid;
        if !grace.is_zero() {
            let _ = rustix::process::kill_process_group(pid, Signal::TERM);
            let until = Instant::now() + grace;
            while Instant::now() < until {
                if matches!(
                    rustix::process::waitid(
                        WaitId::Pid(pid),
                        WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT,
                    ),
                    Ok(Some(_))
                ) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        // An agent's tree in a verified cgroup: the kernel kills every
        // member, forks in flight included; the supervisor is outside it.
        #[cfg(target_os = "linux")]
        if state.mode == Mode::Agent
            && let Some(cg) = &state.cgroup
        {
            let _ = cg.kill();
        }
        let _ = rustix::process::kill_process_group(pid, Signal::KILL);
    }
    finish_root(state);
    match state.mode {
        Mode::Agent => {
            #[allow(unused_mut)]
            let mut residual = chase_descendants();
            #[cfg(target_os = "linux")]
            if let Some(cg) = &state.cgroup {
                residual.extend(cgroup_leftovers(cg));
            }
            residual
        }
        // The person's tree is stopped like their other trees: its group.
        Mode::Released => Vec::new(),
    }
}

/// Wait (bounded) for the workload and everything below it to empty;
/// what is still there is residual.
#[cfg(target_os = "linux")]
fn cgroup_leftovers(cg: &super::cgroup::Cgroup) -> Vec<(u32, u64)> {
    let deadline = Instant::now() + CLEANUP_WITHIN;
    while Instant::now() < deadline {
        if cg.empty() {
            return Vec::new();
        }
        let _ = cg.kill();
        // Members killed by the kernel may be our children: reap them.
        for pid in children() {
            if let Some(p) = Pid::from_raw(pid as i32) {
                let _ = rustix::process::waitpid(Some(p), WaitOptions::NOHANG);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::fs::read_to_string(cg.workload.join("cgroup.procs"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.trim().parse::<u32>().ok())
        .map(|pid| (pid, start_time(pid).unwrap_or(0)))
        .collect()
}

#[cfg(target_os = "linux")]
fn chase_descendants() -> Vec<(u32, u64)> {
    let deadline = Instant::now() + CLEANUP_WITHIN;
    for _ in 0..CLEANUP_ROUNDS {
        let kids = children();
        if kids.is_empty() {
            return Vec::new();
        }
        // Each is our child and not yet reaped: its id is still its own.
        for pid in &kids {
            if let Some(p) = Pid::from_raw(*pid as i32) {
                let _ = rustix::process::kill_process(p, Signal::KILL);
            }
        }
        // Killing a child reparents its children to us: the next round
        // finds them.
        for pid in &kids {
            if let Some(p) = Pid::from_raw(*pid as i32) {
                let _ = rustix::process::waitpid(Some(p), WaitOptions::NOHANG);
            }
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    // Last reap of anything that died in the final round.
    for pid in children() {
        if let Some(p) = Pid::from_raw(pid as i32) {
            let _ = rustix::process::waitpid(Some(p), WaitOptions::NOHANG);
        }
    }
    children()
        .into_iter()
        .map(|pid| (pid, start_time(pid).unwrap_or(0)))
        .collect()
}

#[cfg(not(target_os = "linux"))]
fn chase_descendants() -> Vec<(u32, u64)> {
    // No subreaper here: descendants that left the root's group are not
    // the supervisor's children (ADR 0102 section 3).
    Vec::new()
}

/// Every process as (pid, parent pid, start time), from `/proc`.
#[cfg(target_os = "linux")]
fn proc_table() -> Vec<(u32, u32, u64)> {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in dir.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        if let Some((ppid, start)) = stat(pid) {
            out.push((pid, ppid, start));
        }
    }
    out
}

/// The supervisor's children (living or zombie).
#[cfg(target_os = "linux")]
fn children() -> Vec<u32> {
    let me = std::process::id();
    proc_table()
        .into_iter()
        .filter(|(_, ppid, _)| *ppid == me)
        .map(|(pid, _, _)| pid)
        .collect()
}

/// Parent pid and start time from `/proc/<pid>/stat`.
#[cfg(target_os = "linux")]
fn stat(pid: u32) -> Option<(u32, u64)> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = &text[text.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // After the name: state (3), ppid (4), ... starttime (22).
    let ppid = fields.get(1)?.parse().ok()?;
    let start = fields.get(19)?.parse().ok()?;
    Some((ppid, start))
}

/// A process's start time: Linux clock ticks since boot; `None` elsewhere
/// (and when it cannot be read).
pub fn start_time(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        stat(pid).map(|(_, start)| start)
    }
    // macOS: microseconds since 1970, read through E-06 (approved); `None`
    // once the process is gone.
    #[cfg(target_os = "macos")]
    {
        ide_sys::process_metrics::read(pid)
            .ok()
            .map(|usage| usage.start)
            .filter(|start| *start != 0)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::inherited_descriptors;

    #[test]
    fn descriptors_without_close_on_exec_from_3_up_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("fd")).unwrap();
        std::fs::create_dir(dir.path().join("fdinfo")).unwrap();
        for (fd, flags) in [
            (0, "02"),
            (2, "02"),
            (3, "02000002"),
            (7, "02"),
            (142, "0"),
            (9, "02004000"),
        ] {
            std::fs::write(dir.path().join(format!("fd/{fd}")), "").unwrap();
            std::fs::write(
                dir.path().join(format!("fdinfo/{fd}")),
                format!("pos:\t0\nflags:\t{flags}\nmnt_id:\t15\n"),
            )
            .unwrap();
        }
        // Listed but gone by the time its fdinfo is read: not counted.
        std::fs::write(dir.path().join("fd/11"), "").unwrap();
        assert_eq!(inherited_descriptors(dir.path()), vec![7, 142]);
    }

    #[test]
    fn this_test_process_reports_a_pipe_opened_without_close_on_exec() {
        let before = inherited_descriptors(std::path::Path::new("/proc/self"));
        let (r, _w) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::empty()).unwrap();
        let raw = std::os::fd::AsRawFd::as_raw_fd(&r);
        let after = inherited_descriptors(std::path::Path::new("/proc/self"));
        assert!(after.contains(&raw) && !before.contains(&raw), "{after:?}");
    }
}
