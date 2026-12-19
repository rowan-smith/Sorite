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
//!   before the first call as the API requires. Every field is a plain
//!   integer, so any contents written are valid.
//! - **Thread identity.** A process created with `CREATE_SUSPENDED` has
//!   exactly one thread, suspended once, and runs nothing until it is
//!   resumed. The snapshot is filtered by the child's pid, which cannot be
//!   reused while `Child` holds the process handle; exactly one thread
//!   must be found, or the start fails. A suspended thread cannot exit on
//!   its own, so its id stays its own between the snapshot and
//!   `OpenThread`; another process terminating it is the one residual
//!   window, and then `ResumeThread` fails and the start fails closed.
//! - **Suspend count.** `ResumeThread` returns the previous suspend count:
//!   it must be exactly 1 (ours). 0 means the thread was not suspended
//!   (it already ran: fail), more than 1 means someone else suspended it
//!   too (it stays suspended: fail), `u32::MAX` is an error. On every
//!   failure the process is killed and reaped.
//! - **Parent dying during creation.** Between the start and the job
//!   assignment a crash of Sorite leaves a suspended process that never
//!   ran an instruction and is not in the job; it holds no resources but
//!   its own and is reported by the residual records of the caller.
//! - **Threads.** `Owned` holds a raw handle and is neither `Send` nor
//!   `Sync`; everything happens on the calling thread.
#![allow(unsafe_code)] // Register entry E-02 (ADR 0064).

use std::io;
use std::mem::size_of;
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

pub(crate) fn spawn_suspended(
    command: &mut Command,
    flags: u32,
    assign: &mut dyn FnMut(&Child) -> io::Result<()>,
) -> io::Result<Child> {
    command.creation_flags(flags | CREATE_SUSPENDED);
    let mut child = command.spawn()?;
    match assign(&child).and_then(|()| resume_only_thread(child.id())) {
        Ok(()) => Ok(child),
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(err)
        }
    }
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
    match previous {
        1 => Ok(()),
        u32::MAX => Err(io::Error::last_os_error()),
        0 => Err(io::Error::other(
            "the new process's thread was not suspended",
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
    let mut found = Vec::new();
    // SAFETY: `snapshot.0` is a valid snapshot handle; `entry` is ours,
    // initialised, with dwSize set to its size.
    let mut more = unsafe { Thread32First(snapshot.0, &mut entry) } != 0;
    let mut seen = 0usize;
    while more && seen < MAX_THREADS {
        if entry.th32OwnerProcessID == pid {
            found.push(entry.th32ThreadID);
        }
        seen += 1;
        // SAFETY: as for Thread32First.
        more = unsafe { Thread32Next(snapshot.0, &mut entry) } != 0;
    }
    match found.as_slice() {
        [only] => Ok(*only),
        [] => Err(io::Error::other("the new process has no thread")),
        many => Err(io::Error::other(format!(
            "the new process has {} threads, not one",
            many.len()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn cmd(args: &str) -> Command {
        let mut c = Command::new("cmd");
        c.args(["/C", args]);
        c
    }

    #[test]
    fn the_child_runs_only_after_its_assignment_and_keeps_the_callers_flags() {
        let mut seen = Vec::new();
        let mut c = cmd("exit 7");
        let mut child = spawn_suspended(&mut c, CREATE_NO_WINDOW, &mut |child| {
            // Suspended: exactly one thread, not yet resumed.
            seen.push(only_thread(child.id()).is_ok());
            Ok(())
        })
        .unwrap();
        assert_eq!(seen, [true]);
        assert_eq!(child.wait().unwrap().code(), Some(7));
    }

    #[test]
    fn a_failed_assignment_kills_the_suspended_child() {
        let mut pid = 0;
        let mut c = cmd("exit 0");
        let err = spawn_suspended(&mut c, CREATE_NO_WINDOW, &mut |child| {
            pid = child.id();
            Err(io::Error::other("no job"))
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "no job");
        assert!(pid != 0);
        // Killed and reaped: no thread of it remains.
        assert!(only_thread(pid).is_err());
    }

    #[test]
    fn a_running_process_is_not_one_thread_suspended_once() {
        // This test process has several threads and is not suspended.
        assert!(
            only_thread(std::process::id()).is_err() || {
                // A single-threaded test runner: resuming must still refuse
                // (count 0).
                resume_only_thread(std::process::id()).is_err()
            }
        );
    }
}
