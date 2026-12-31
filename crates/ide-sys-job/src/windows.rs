//! Register entry E-02: suspended start, job assignment, resume.
//!
//! # Safety
//!
//! - **Operations.** Only `CreateToolhelp32Snapshot` with
//!   `TH32CS_SNAPTHREAD`, `Thread32First`, `Thread32Next`, `OpenThread`
//!   with `THREAD_SUSPEND_RESUME` only, `ResumeThread` and `CloseHandle`.
//!   The process itself is started, killed and waited for through `std`.
//! - **Handles.** The snapshot and the thread handle are each owned by an
//!   [`Owned`] value that closes them exactly once, in `Drop`, on every
//!   path (errors and panics included); neither leaves this module. An
//!   invalid snapshot (`INVALID_HANDLE_VALUE`) or a null thread handle is
//!   never wrapped.
//! - **Buffers.** `THREADENTRY32` is a value owned by the calling
//!   function, zero-initialised, with `dwSize` set to its exact size
//!   before each call as the API requires. Every field is a plain
//!   integer, so any contents written are valid. An entry whose reported
//!   size does not cover the owner process id fails the start.
//! - **Thread identity.** A process created with `CREATE_SUSPENDED` has
//!   exactly one thread, suspended once, and runs nothing until it is
//!   resumed. The snapshot is filtered by the child's pid, which cannot be
//!   reused while `Child` holds the process handle; exactly one thread
//!   must be found, or the start fails. A walk that reaches its bound
//!   fails too. A suspended thread cannot exit on its own, so its id stays
//!   its own between the snapshot and `OpenThread` unless another process
//!   terminates it. In that window (microseconds, and only through a
//!   process of the same user acting on purpose) the id can be reused by
//!   a thread of an unrelated process: `OpenThread` would then open that
//!   thread and `ResumeThread` decrement *its* suspend count. If that
//!   count was 1 the start is reported successful although the child's
//!   only thread is gone (the child then exits; nothing escapes the job).
//!   Binding the handle to the child (`GetProcessIdOfThread`) would close
//!   this but is not a registered operation; it is a recorded residual.
//! - **Suspend count.** `ResumeThread` returns the previous suspend count:
//!   it must be exactly 1 (ours). 0 means the thread was not suspended:
//!   something resumed it before its assignment, so it may have run, and
//!   started processes, outside the job (fail, and say so); more than 1
//!   means someone else suspended it too (it stays suspended: fail);
//!   `u32::MAX` is an error. On every failure, and on a panic in the
//!   caller's assignment, the process is killed and reaped.
//! - **Parent dying during creation.** Between the start and the job
//!   assignment a crash of Sorite leaves a suspended process that never
//!   ran an instruction and is not in the job. It holds only its own
//!   resources and stays until it is killed or the session ends. Nothing
//!   records it (ADR 0102 section 4, residual 1); a test shows it ran
//!   nothing.
//! - **Threads.** `Owned` holds a raw handle and is neither `Send` nor
//!   `Sync`; everything happens on the calling thread.
#![allow(unsafe_code)] // Register entry E-02 (ADR 0064).

use std::io;
use std::mem::{offset_of, size_of};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
};

/// Threads examined at most in one snapshot walk.
const MAX_THREADS: usize = 1 << 20;

/// A handle this module opened and closes once.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle was returned valid by CreateToolhelp32Snapshot
        // or OpenThread, is owned only by this value and is closed once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Kills and reaps the child when dropped armed: a failure, or a panic in
/// the caller's assignment, never leaves a suspended process behind.
struct KillUnlessResumed(Option<Child>);

impl KillUnlessResumed {
    fn disarm(mut self) -> Child {
        self.0.take().expect("armed until disarmed")
    }
}

impl Drop for KillUnlessResumed {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            // Only wait for a process that was killed: a failed kill must
            // not block forever on a process that never runs.
            if child.kill().is_ok() {
                let _ = child.wait();
            }
        }
    }
}

pub(crate) fn spawn_suspended(
    command: &mut Command,
    flags: u32,
    assign: &mut dyn FnMut(&Child) -> io::Result<()>,
) -> io::Result<Child> {
    command.creation_flags(flags | CREATE_SUSPENDED);
    let guard = KillUnlessResumed(Some(command.spawn()?));
    let child = guard.0.as_ref().expect("armed");
    assign(child)?;
    resume_only_thread(child.id())?;
    Ok(guard.disarm())
}

/// Resume the one thread of suspended process `pid`, requiring that it
/// is the only one and was suspended exactly once.
fn resume_only_thread(pid: u32) -> io::Result<()> {
    let thread = only_thread(pid)?;
    // SAFETY: plain call with an access mask, a BOOL and a thread id; it
    // returns a new handle or null and touches no memory of ours.
    let raw = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, thread) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    let handle = Owned(raw);
    // SAFETY: `handle.0` is a valid thread handle with
    // THREAD_SUSPEND_RESUME, owned by `handle` for the whole call.
    let previous = unsafe { ResumeThread(handle.0) };
    if previous == u32::MAX {
        return Err(io::Error::last_os_error());
    }
    previous_count(previous)
}

/// What `ResumeThread`'s previous suspend count says about our start.
fn previous_count(previous: u32) -> io::Result<()> {
    match previous {
        1 => Ok(()),
        0 => Err(io::Error::other(
            "the new process was resumed by something else before it was in its job, so containment may have been bypassed; it was stopped",
        )),
        n => Err(io::Error::other(format!(
            "the new process's thread was suspended {n} times; it stays suspended"
        ))),
    }
}

/// The id of the only thread of `pid`, from a thread snapshot.
fn only_thread(pid: u32) -> io::Result<u32> {
    // SAFETY: plain call with flags and a pid (ignored for threads); it
    // returns a new handle or INVALID_HANDLE_VALUE.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if raw == INVALID_HANDLE_VALUE || raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    let snapshot = Owned(raw);
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        cntUsage: 0,
        th32ThreadID: 0,
        th32OwnerProcessID: 0,
        tpBasePri: 0,
        tpDeltaPri: 0,
        dwFlags: 0,
    };
    // The entry must cover the owner id to be read.
    let needed = offset_of!(THREADENTRY32, th32OwnerProcessID) + size_of::<u32>();
    let mut entries = Vec::new();
    // SAFETY: `snapshot.0` is a valid snapshot handle; `entry` is ours,
    // initialised, with dwSize set to its size.
    let mut more = unsafe { Thread32First(snapshot.0, &mut entry) } != 0;
    while more {
        if entries.len() >= MAX_THREADS {
            return Err(io::Error::other(
                "too many threads on the system to confirm the new process has only one",
            ));
        }
        // An entry that does not cover the owner id could hide a thread of
        // the child: fail closed.
        if (entry.dwSize as usize) < needed {
            return Err(io::Error::other(
                "a thread snapshot entry was too short to confirm the new process has only one thread",
            ));
        }
        entries.push((entry.th32OwnerProcessID, entry.th32ThreadID));
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        // SAFETY: as for Thread32First.
        more = unsafe { Thread32Next(snapshot.0, &mut entry) } != 0;
    }
    select_only(pid, &entries)
}

/// From (owner pid, thread id) pairs: the one thread of `pid`, or why not.
fn select_only(pid: u32, entries: &[(u32, u32)]) -> io::Result<u32> {
    let found: Vec<u32> = entries
        .iter()
        .filter(|(owner, _)| *owner == pid)
        .map(|(_, thread)| *thread)
        .collect();
    match found.as_slice() {
        [only] => Ok(*only),
        [] => Err(io::Error::other("the new process has no thread")),
        many => Err(io::Error::other(format!(
            "the new process has {} threads, not one",
            many.len()
        ))),
    }
}

/// UP-004 validation (ADR 0064, ADR 0102 section 4). The helper modes run
/// this test binary again (`e02_helper`), so no other program is needed.
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::time::Duration;
    use win32job::{ExtendedLimitInfo, Job};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    const MODE: &str = "SORITE_E02_MODE";
    const ARG: &str = "SORITE_E02_ARG";

    fn cmd(args: &str) -> Command {
        let mut c = Command::new("cmd");
        c.args(["/D", "/C", args]);
        c
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sorite-e02-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    /// This test binary, running only [`e02_helper`] in `mode`.
    fn helper(mode: &str, arg: &Path) -> Command {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", "windows::tests::e02_helper", "--test-threads=1"])
            .env(MODE, mode)
            .env(ARG, arg)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        c
    }

    fn kill_on_close_job() -> Job {
        let mut info = ExtendedLimitInfo::new();
        info.limit_kill_on_job_close();
        Job::create_with_limit_info(&info).unwrap()
    }

    fn assign(job: &Job, child: &Child) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        job.assign_process(child.as_raw_handle() as isize)
            .map_err(io::Error::other)
    }

    /// A job that only watches: no kill-on-close, so whether a process it
    /// holds is gone can be read from its member list, which (unlike a
    /// pid) cannot come to name another process.
    fn witness() -> Job {
        Job::create().unwrap()
    }

    /// Whether `job` lost every member within a few seconds.
    fn emptied(job: &Job) -> bool {
        for _ in 0..50 {
            if job.query_process_id_list().unwrap().is_empty() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    fn alive(pid: u32) -> bool {
        let out = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
    }

    /// Not a test of its own: does nothing unless started by a test in a
    /// helper mode.
    #[test]
    fn e02_helper() {
        let (Ok(mode), Some(arg)) = (std::env::var(MODE), std::env::var_os(ARG)) else {
            return;
        };
        let arg = PathBuf::from(arg);
        match mode.as_str() {
            // The first thing it does: leave a mark.
            "marker" => std::fs::write(&arg, b"ran").unwrap(),
            // Try to start a process outside its job.
            "breakaway" => {
                let mut c = cmd("exit 0");
                c.creation_flags(CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW);
                let result = match c.spawn() {
                    Ok(mut child) => {
                        let _ = child.wait();
                        "allowed".to_owned()
                    }
                    Err(err) => format!("refused {}", err.raw_os_error().unwrap_or(0)),
                };
                std::fs::write(&arg, result).unwrap();
            }
            // Start a marker child suspended and die before assigning it.
            "die" => {
                let marker = arg.with_extension("marker");
                let mut c = helper("marker", &marker);
                let _ = spawn_suspended(&mut c, CREATE_NO_WINDOW, &mut |child| {
                    std::fs::write(&arg, child.id().to_string()).unwrap();
                    std::process::abort();
                });
                unreachable!("the helper aborts during creation");
            }
            // The same, by a parent that put itself into a job first. What
            // it starts is in that job from its first instant, paused or not.
            "die in a job" => {
                let own = kill_on_close_job();
                own.assign_current_process().unwrap();
                let mut c = cmd("exit 0");
                let _ = spawn_suspended(&mut c, CREATE_NO_WINDOW, &mut |child| {
                    std::fs::write(&arg, child.id().to_string()).unwrap();
                    std::process::abort();
                });
                unreachable!("the helper aborts during creation");
            }
            other => panic!("unknown helper mode {other}"),
        }
    }

    #[test]
    fn the_child_runs_nothing_before_its_assignment_and_everything_after() {
        let marker = temp("before-assign");
        let _ = std::fs::remove_file(&marker);
        let job = kill_on_close_job();
        let mut threads = Vec::new();
        let mut c = helper("marker", &marker);
        let mut child = spawn_suspended(&mut c, CREATE_NO_WINDOW, &mut |child| {
            threads.push(only_thread(child.id()).is_ok());
            // Given time, a running child would have left its mark.
            std::thread::sleep(Duration::from_millis(500));
            assert!(!marker.exists(), "the child ran before its assignment");
            assign(&job, child)
        })
        .unwrap();
        assert_eq!(threads, [true], "one suspended thread during assignment");
        assert!(child.wait().unwrap().success());
        assert!(marker.exists(), "the child ran after its resume");
    }

    #[test]
    fn nested_jobs_hold_the_child_and_the_grandchild_of_a_cmd_shim() {
        let script = temp("shim.cmd");
        std::fs::write(&script, "@ping -n 6 127.0.0.1 >NUL\r\n").unwrap();
        // The outer job stands for the GitHub runner's job, or any job
        // Sorite itself runs in.
        let outer = kill_on_close_job();
        let inner = kill_on_close_job();
        let mut c = cmd(script.to_str().unwrap());
        let mut child = spawn_suspended(&mut c, CREATE_NO_WINDOW, &mut |child| {
            assign(&outer, child)?;
            assign(&inner, child)
        })
        .unwrap();
        // cmd.exe starts ping: both are in both jobs.
        let mut members = Vec::new();
        for _ in 0..50 {
            members = inner.query_process_id_list().unwrap();
            if members.len() >= 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let outer_members = outer.query_process_id_list().unwrap();
        assert!(members.len() >= 2, "shim and grandchild: {members:?}");
        assert!(members.contains(&(child.id() as usize)));
        for pid in &members {
            assert!(outer_members.contains(pid), "{pid} in the outer job too");
        }
        // Kill-on-close ends both well before ping's 5 s (the exit code
        // of a process killed this way is not a failure code, so time and
        // membership say it, not the status).
        let closed = std::time::Instant::now();
        drop(inner);
        child.wait().unwrap();
        assert!(
            closed.elapsed() < Duration::from_secs(3),
            "killed with its job, not finished: {:?}",
            closed.elapsed()
        );
        let mut left = outer.query_process_id_list().unwrap();
        for _ in 0..30 {
            if left.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
            left = outer.query_process_id_list().unwrap();
        }
        assert!(left.is_empty(), "the grandchild went too: {left:?}");
    }

    #[test]
    fn a_process_in_the_job_cannot_break_away() {
        let report = temp("breakaway.txt");
        let _ = std::fs::remove_file(&report);
        let job = kill_on_close_job();
        let mut c = helper("breakaway", &report);
        let mut child =
            spawn_suspended(&mut c, CREATE_NO_WINDOW, &mut |child| assign(&job, child)).unwrap();
        assert!(child.wait().unwrap().success());
        let result = std::fs::read_to_string(&report).unwrap();
        // ERROR_ACCESS_DENIED: the job never allows breakaway.
        assert_eq!(result, "refused 5");
    }

    #[test]
    fn a_child_resumed_before_its_resume_is_stopped_as_a_possible_bypass() {
        let watch = witness();
        let job = kill_on_close_job();
        let mut started = 0;
        let mut c = cmd("ping -n 10 127.0.0.1 >NUL");
        let err = spawn_suspended(&mut c, CREATE_NO_WINDOW, &mut |child| {
            started = child.id() as usize;
            assign(&watch, child)?;
            assign(&job, child)?;
            // Someone else resumes it first (suspend count 1 -> 0).
            resume_only_thread(child.id())
        })
        .unwrap_err();
        assert!(
            err.to_string()
                .contains("containment may have been bypassed"),
            "{err}"
        );
        // Seen as the job's list sees it, which has once still named it at
        // the first look. Left alone it would run for nine seconds, so
        // what is gone within three was killed.
        let returned = std::time::Instant::now();
        let mut looks = 1;
        while watch.query_process_id_list().unwrap().contains(&started) {
            assert!(
                returned.elapsed() < Duration::from_secs(3),
                "the resumed child was killed; alive: {}",
                alive(u32::try_from(started).unwrap())
            );
            std::thread::sleep(Duration::from_millis(1));
            looks += 1;
        }
        eprintln!(
            "gone from the list at look {looks}, {:?}",
            returned.elapsed()
        );
        // It ran for a moment and may have started `ping`, which ends with
        // the job the caller gives up, as `ide-process` does.
        drop(job);
        assert!(emptied(&watch), "what it started went with its job");
    }

    #[test]
    fn suspend_counts_other_than_one_fail() {
        assert!(previous_count(1).is_ok());
        assert!(previous_count(0).is_err());
        let err = previous_count(2).unwrap_err().to_string();
        assert!(err.contains("suspended 2 times"), "{err}");
    }

    #[test]
    fn a_second_thread_is_refused() {
        assert_eq!(select_only(7, &[(1, 10), (7, 70)]).unwrap(), 70);
        let err = select_only(7, &[(7, 70), (1, 10), (7, 71)]).unwrap_err();
        assert!(err.to_string().contains("2 threads"), "{err}");
        assert!(select_only(7, &[(1, 10)]).is_err());
    }

    #[test]
    fn a_failed_assignment_kills_the_suspended_child() {
        let watch = witness();
        let mut c = cmd("ping -n 10 127.0.0.1 >NUL");
        let err = spawn_suspended(&mut c, CREATE_NO_WINDOW, &mut |child| {
            assign(&watch, child)?;
            Err(io::Error::other("no job"))
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "no job");
        assert!(emptied(&watch), "the suspended child was killed");
    }

    #[test]
    fn a_panic_during_assignment_kills_the_suspended_child() {
        let watch = witness();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut c = cmd("ping -n 10 127.0.0.1 >NUL");
            let _ = spawn_suspended(&mut c, CREATE_NO_WINDOW, &mut |child| {
                assign(&watch, child).unwrap();
                panic!("assignment panicked");
            });
        }));
        assert!(caught.is_err());
        assert!(emptied(&watch), "the suspended child was killed");
    }

    #[test]
    fn a_parent_dying_during_creation_leaves_a_child_that_ran_nothing() {
        let pid_file = temp("die.pid");
        let marker = pid_file.with_extension("marker");
        let _ = std::fs::remove_file(&pid_file);
        let _ = std::fs::remove_file(&marker);
        let status = helper("die", &pid_file).status().unwrap();
        assert!(!status.success(), "the helper died: {status:?}");
        let pid: u32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        std::thread::sleep(Duration::from_millis(500));
        // The residual ADR 0102 records: still there, suspended, and it
        // executed nothing.
        let left = alive(pid);
        assert!(!marker.exists(), "the orphan ran");
        if left {
            let _ = Command::new("taskkill")
                .args(["/F", "/PID", &pid.to_string()])
                .status();
        }
        assert!(left, "the suspended orphan stays until killed or logoff");
        assert!(!marker.exists());
    }

    /// How the gap could be closed without another system call (P4H-019):
    /// nothing in Sorite does this yet.
    #[test]
    fn a_dying_parent_in_a_job_of_its_own_takes_the_paused_child_with_it() {
        let pid_file = temp("die-in-job.pid");
        let _ = std::fs::remove_file(&pid_file);
        let status = helper("die in a job", &pid_file).status().unwrap();
        assert!(!status.success(), "the helper died: {status:?}");
        let pid: u32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let gone = (0..50).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            !alive(pid)
        });
        if !gone {
            let _ = Command::new("taskkill")
                .args(["/F", "/PID", &pid.to_string()])
                .status();
        }
        assert!(gone, "the paused child outlived its parent's job");
    }

    /// Measurement (P4H-019): from the moment a paused child is known until
    /// it is in its job, and until it runs. A parent killed before the first
    /// leaves the child behind; after it the job, which closes with the
    /// parent, takes the child along.
    #[test]
    #[ignore = "prints a measurement"]
    fn measure_how_long_a_start_is_paused() {
        let (mut alone, mut paused) = (Vec::new(), Vec::new());
        for _ in 0..300 {
            let job = kill_on_close_job();
            let mut from = std::time::Instant::now();
            let mut held = Duration::ZERO;
            let mut child = spawn_suspended(&mut cmd("exit 0"), CREATE_NO_WINDOW, &mut |child| {
                from = std::time::Instant::now();
                let done = assign(&job, child);
                held = from.elapsed();
                done
            })
            .unwrap();
            paused.push(from.elapsed());
            alone.push(held);
            child.wait().unwrap();
        }
        for (what, mut gaps) in [("outside its job", alone), ("paused", paused)] {
            gaps.sort_unstable();
            println!(
                "{what} for {:?} (middle), {:?} (95 of 100), {:?} at most",
                gaps[150], gaps[285], gaps[299]
            );
        }
    }

    /// Prints the console window handle of the PowerShell it runs in.
    const CONSOLE_PROBE: &str = "Add-Type -Namespace SoriteTest -Name Console -MemberDefinition '[DllImport(\"kernel32.dll\")] public static extern System.IntPtr GetConsoleWindow();'; [SoriteTest.Console]::GetConsoleWindow().ToInt64()";

    fn console_window(flags: u32) -> String {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let ps = Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let mut c = Command::new(ps);
        c.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            CONSOLE_PROBE,
        ])
        .stdout(std::process::Stdio::piped());
        let job = kill_on_close_job();
        let child = spawn_suspended(&mut c, flags, &mut |child| assign(&job, child)).unwrap();
        let out = child.wait_with_output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    #[test]
    fn the_callers_creation_flags_reach_the_child() {
        // CREATE_NO_WINDOW: a console without a window.
        assert_eq!(console_window(CREATE_NO_WINDOW), "0");
        // The probe tells the difference: a new console has a window
        // (unless the runner has no desktop, where it reports 0 too).
        let new_console = console_window(CREATE_NEW_CONSOLE);
        assert!(!new_console.is_empty(), "the probe ran");
        eprintln!("console window with CREATE_NEW_CONSOLE: {new_console}");
    }
}
