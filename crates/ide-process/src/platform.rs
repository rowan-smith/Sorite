//! Process-tree ownership per platform.
//!
//! Unix: the child starts a new process group whose id is its pid. The
//! monitor waits for the root with `waitid(WNOWAIT)`, which leaves it as a
//! zombie: its pid, and therefore the group id, cannot be reused until it is
//! reaped. Signals go to the group only while the root is unreaped, and
//! reaping happens under the same lock, so an unrelated process can never
//! be signalled. Descendants that create their own session or group
//! (daemons) leave the tree and are not tracked.
//!
//! Windows: the child is assigned to a job object configured to kill every
//! member when the job is closed. Closing the job kills the tree. Every
//! child starts suspended and is in its job before it runs (register entry
//! E-02), so neither it nor a grandchild can run outside the job.
//! Every child is created without a console window (`CREATE_NO_WINDOW`):
//! supervised processes are never interactive.

use std::process::{Child, Command, ExitStatus};

use crate::Shared;

#[cfg(unix)]
mod imp {
    use super::*;
    use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group};

    #[derive(Debug)]
    pub(crate) struct Tree {
        group: Pid,
    }

    pub(crate) fn prepare(command: &mut Command) {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }

    /// How much a tree that gives way yields: at 10 a busy processor gives it
    /// about a ninth of what it gives a program of normal priority.
    const YIELDING: i32 = 10;

    /// Lower the priority of the group that `root` leads, not reaped yet.
    /// What the group starts later inherits it. A system that refuses leaves
    /// the tree as it is: it runs all the same.
    pub(crate) fn give_way(root: u32) {
        let group = i32::try_from(root).ok().and_then(Pid::from_raw);
        if let Some(group) = group
            && let Err(err) = rustix::process::setpriority_pgrp(Some(group), YIELDING)
        {
            log::debug!("process group {root} keeps its priority: {err}");
        }
    }

    /// Run `start`, which starts a program, so that the program has the
    /// lower priority from its first instant. [`give_way`] comes after it
    /// runs and misses what it is just starting. Linux only, where a thread
    /// has a priority of its own that a program started from it inherits:
    /// it cannot be raised again, so the thread is for this alone.
    pub(crate) fn yielding<T: Send>(start: impl FnOnce() -> T + Send) -> T {
        let mut start = Some(start);
        #[cfg(target_os = "linux")]
        {
            let started = std::thread::scope(|scope| {
                let start = &mut start;
                std::thread::Builder::new()
                    .name("sorite-yielding-start".into())
                    .spawn_scoped(scope, move || {
                        let _ = rustix::process::setpriority_process(None, YIELDING);
                        start.take().map(|start| start())
                    })
                    .ok()
                    .and_then(|thread| match thread.join() {
                        Ok(started) => started,
                        Err(panic) => std::panic::resume_unwind(panic),
                    })
            });
            if let Some(started) = started {
                return started;
            }
        }
        // No thread to be had: `give_way` does what it can.
        start.take().expect("not started")()
    }

    impl Tree {
        pub(crate) fn adopt(child: &Child) -> std::io::Result<Self> {
            if cfg!(target_os = "openbsd") {
                // No `waitid(WNOWAIT)`: the group cannot be signalled safely.
                return Err(std::io::Error::other(
                    "process-tree ownership is not supported on this platform",
                ));
            }
            let group = Pid::from_child(child);
            Ok(Self { group })
        }

        /// Callers hold the state lock and have checked `!reaped`.
        pub(crate) fn kill(&self) {
            let _ = kill_process_group(self.group, Signal::KILL);
        }

        pub(crate) fn terminate(&self) {
            let _ = kill_process_group(self.group, Signal::TERM);
        }
    }

    pub(crate) fn wait_then_reap(child: &mut Child, shared: &Shared) -> Option<ExitStatus> {
        let pid = Pid::from_child(child);
        // Whether the root is known to be an unreaped zombie, so its group
        // id cannot have been reused.
        let mut zombie = false;
        #[cfg(not(target_os = "openbsd"))]
        loop {
            match rustix::process::waitid(
                WaitId::Pid(pid),
                WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
            ) {
                // macOS reports a stopped (or continued) child here even
                // though only exits were asked for; with NOWAIT the state
                // stays, so poll gently until it really ends.
                Ok(Some(status)) if status.stopped() || status.continued() => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    continue;
                }
                Ok(_) => {
                    zombie = true;
                    break;
                }
                Err(rustix::io::Errno::INTR) => continue,
                Err(err) => {
                    log::warn!("waitid failed for {}: {err}", shared.pid);
                    break;
                }
            }
        }
        // The root is a zombie: the group id is still ours. Remove any
        // descendants left in the group, then reap. If waiting failed the
        // root may already be gone and its id reused: no signal is sent,
        // and later kills are refused because the state says reaped.
        let mut state = crate::lock(&shared.state);
        if !zombie {
            // Stop signalling first, then wait without holding the lock:
            // the root may still be running, and a caller's kill must not
            // block on this thread.
            state.reaped = true;
            drop(state);
            let status = child.wait().ok();
            shared.changed.notify_all();
            return status;
        }
        let _ = kill_process_group(pid, Signal::KILL);
        // A zombie: reaping does not block.
        let status = child.wait().ok();
        state.reaped = true;
        shared.changed.notify_all();
        status
    }

    pub(crate) fn describe(status: &ExitStatus) -> String {
        use std::os::unix::process::ExitStatusExt;
        match (status.code(), status.signal()) {
            (Some(code), _) => format!("exit code {code}"),
            (None, Some(signal)) => format!("signal {signal}"),
            _ => status.to_string(),
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::os::windows::io::{AsHandle, AsRawHandle};
    use std::sync::Mutex;
    use win32job::{ExtendedLimitInfo, Job};

    #[derive(Debug)]
    pub(crate) struct Tree {
        /// Closing the job kills every process in it.
        job: Mutex<Option<Job>>,
        /// A handle of our own to the root process (a duplicate of the
        /// one `Child` holds): reads its memory, and keeps its pid from
        /// being reused while the tree is known.
        root: std::os::windows::io::OwnedHandle,
    }

    /// `CREATE_NO_WINDOW`: a console program gets a console without a
    /// window. Without it, a console program started by a GUI-subsystem
    /// parent (the release application has no console) gets a new, visible
    /// console window, which with Windows Terminal as the default terminal
    /// opens a terminal window that takes focus. Descendants inherit the
    /// hidden console, so they stay windowless too. GUI programs ignore the
    /// flag. Interactive sessions never come through here: the integrated
    /// terminal uses a pseudo console (`ide-terminal`).
    pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub(crate) fn prepare(command: &mut Command) {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    /// Start `command` through the suspended start (E-02): its job exists
    /// first and holds it before it runs. The flag says whether the process
    /// was started (so a failure is a containment failure, and the
    /// spawner killed it) or not.
    ///
    /// `affinity` restricts the job to those processors from the start
    /// (agent trees' CPU placement, ADR 0102 section 5). `gives_way` has
    /// every process of it run below normal priority.
    pub(crate) fn spawn_suspended_in_job(
        command: &mut Command,
        affinity: Option<usize>,
        gives_way: bool,
    ) -> Result<(Child, Tree), (std::io::Error, bool)> {
        let mut info = ExtendedLimitInfo::new();
        info.limit_kill_on_job_close();
        if let Some(mask) = affinity {
            info.limit_affinity(mask);
        }
        if gives_way {
            info.limit_priority_class(win32job::PriorityClass::BelowNormal);
        }
        let job =
            Job::create_with_limit_info(&info).map_err(|e| (std::io::Error::other(e), false))?;
        let mut started = false;
        let mut child = ide_sys_job::spawn_suspended(command, CREATE_NO_WINDOW, &mut |child| {
            started = true;
            job.assign_process(child.as_raw_handle() as isize)
                .map_err(std::io::Error::other)
        })
        .map_err(|e| (e, started))?;
        match child.as_handle().try_clone_to_owned() {
            Ok(root) => Ok((
                child,
                Tree {
                    job: Mutex::new(Some(job)),
                    root,
                },
            )),
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                Err((err, true))
            }
        }
    }

    impl Tree {
        pub(crate) fn adopt(child: &Child) -> std::io::Result<Self> {
            let mut info = ExtendedLimitInfo::new();
            info.limit_kill_on_job_close();
            let job = Job::create_with_limit_info(&info).map_err(std::io::Error::other)?;
            job.assign_process(child.as_raw_handle() as isize)
                .map_err(std::io::Error::other)?;
            let root = child.as_handle().try_clone_to_owned()?;
            Ok(Self {
                job: Mutex::new(Some(job)),
                root,
            })
        }

        /// What the job reports: every process in it (with descendants
        /// that did not break away, including detached daemons), the CPU
        /// time of all of them (ended ones too), and the root's memory.
        /// Read through the job and handles this tree holds; no other
        /// process is opened.
        pub(crate) fn usage(&self) -> crate::TreeUsage {
            let mut usage = crate::TreeUsage::default();
            if let Some(job) = crate::lock(&self.job).as_ref() {
                // The list holds at most 1,024 processes; beyond that the
                // query fails and membership is unavailable.
                usage.members = job.query_process_id_list().ok().map(|list| {
                    list.into_iter()
                        .filter_map(|p| u32::try_from(p).ok())
                        .collect()
                });
                if let Ok(info) = job.query_basic_and_io_accounting_info() {
                    let cpu = info.total_user_time + info.total_kernel_time;
                    usage.cpu_ns = u64::try_from(cpu.as_nanos()).ok();
                    usage.active = Some(info.active_processes);
                }
            }
            if let Ok(m) =
                win32job::utils::get_process_memory_info(self.root.as_raw_handle() as isize)
            {
                usage.root_working_set_kib = u64::try_from(m.working_set_size / 1024).ok();
                usage.root_private_commit_kib = u64::try_from(m.private_usage / 1024).ok();
            }
            usage
        }

        /// An agent tree's usage for its monitored limits: memory as the
        /// sum of the members' private commit, read through handles that
        /// keep each pid its own while open (E-06) and counted only for
        /// pids still in the job after opening; the job's active-process
        /// count; the job's CPU time, ended processes included.
        pub(crate) fn agent_usage(&self) -> crate::budget::Usage {
            use ide_sys::process_metrics::Process;
            let mut usage = crate::budget::Usage::default();
            // The job's lock is held only for each query, never while
            // members are opened, so a kill never waits for a sample.
            let list = || {
                crate::lock(&self.job)
                    .as_ref()
                    .map(|job| job.query_process_id_list())
            };
            {
                let guard = crate::lock(&self.job);
                let Some(job) = guard.as_ref() else {
                    return usage;
                };
                if let Ok(info) = job.query_basic_and_io_accounting_info() {
                    let cpu = info.total_user_time + info.total_kernel_time;
                    usage.cpu_usec = u64::try_from(cpu.as_micros()).ok();
                    usage.processes = Some(u64::from(info.active_processes));
                }
            }
            // Beyond 1,024 members the list query fails: memory is then
            // unavailable for this sample, never a partial sum.
            if let Some(Ok(before)) = list() {
                let opened: Vec<(usize, Process)> = before
                    .into_iter()
                    .filter_map(|pid| {
                        let p = Process::open(u32::try_from(pid).ok()?).ok()?;
                        Some((pid, p))
                    })
                    .collect();
                if let Some(Ok(after)) = list() {
                    let mut kib = 0u64;
                    for (pid, p) in &opened {
                        if !after.contains(pid) {
                            continue;
                        }
                        if let Ok(read) = p.read() {
                            kib += read.memory.private_commit_kib.unwrap_or(0);
                        }
                    }
                    usage.memory_bytes = Some(kib.saturating_mul(1024));
                }
            }
            usage
        }

        /// The root's processor affinity and the system's, read back.
        pub(crate) fn root_affinity(&self) -> Option<(usize, usize)> {
            win32job::utils::get_process_affinity_mask(self.root.as_raw_handle() as isize).ok()
        }

        /// Lift every job limit except kill-on-close (takeover).
        pub(crate) fn lift_limits(&self) -> std::io::Result<()> {
            let guard = crate::lock(&self.job);
            let Some(job) = guard.as_ref() else {
                return Err(std::io::Error::other("the job is closed"));
            };
            let mut info = ExtendedLimitInfo::new();
            info.limit_kill_on_job_close();
            job.set_extended_limit_info(&info)
                .map_err(std::io::Error::other)
        }

        pub(crate) fn kill(&self) {
            drop(crate::lock(&self.job).take());
        }

        /// No polite signal exists; the watchdog kills after the grace.
        pub(crate) fn terminate(&self) {}
    }

    pub(crate) fn wait_then_reap(child: &mut Child, shared: &Shared) -> Option<ExitStatus> {
        // The handle held by `child` keeps the pid from being reused.
        let status = child.wait().ok();
        let mut state = crate::lock(&shared.state);
        shared.tree.kill(); // descendants still in the job
        state.reaped = true;
        shared.changed.notify_all();
        status
    }

    pub(crate) fn describe(status: &ExitStatus) -> String {
        match status.code() {
            Some(code) => format!("exit code {code}"),
            None => status.to_string(),
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    use super::*;

    #[derive(Debug)]
    pub(crate) struct Tree;

    pub(crate) fn prepare(_command: &mut Command) {}

    impl Tree {
        /// Fail closed: without a way to own the tree, nothing runs.
        pub(crate) fn adopt(_child: &Child) -> std::io::Result<Self> {
            Err(std::io::Error::other(
                "process-tree ownership is not supported on this platform",
            ))
        }
        pub(crate) fn kill(&self) {}
        pub(crate) fn terminate(&self) {}
    }

    pub(crate) fn wait_then_reap(child: &mut Child, shared: &Shared) -> Option<ExitStatus> {
        let status = child.wait().ok();
        crate::lock(&shared.state).reaped = true;
        status
    }

    pub(crate) fn describe(status: &ExitStatus) -> String {
        status.to_string()
    }
}

#[cfg(windows)]
pub(crate) use imp::spawn_suspended_in_job;
pub(crate) use imp::{Tree, describe, prepare, wait_then_reap};
#[cfg(unix)]
pub(crate) use imp::{give_way, yielding};
