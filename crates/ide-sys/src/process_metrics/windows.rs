//! Windows process accounting through a query-only handle (register entry
//! E-06).
//!
//! # Safety
//!
//! - **Operations.** Only `OpenProcess` with
//!   `PROCESS_QUERY_LIMITED_INFORMATION` (the least access right that
//!   reads times and memory counters; no right to read memory, change,
//!   wait on or terminate the process), `GetCurrentProcess`,
//!   `GetProcessTimes`, `K32GetProcessMemoryInfo`, `GetExitCodeProcess`
//!   and `CloseHandle`.
//! - **Handles.** A [`Handle`] owns the handle `OpenProcess` returned and
//!   closes it exactly once, in `Drop`; it is never copied out of this
//!   module, so no other code can close or use it. The pseudo-handle of
//!   the current process is never closed (closing it is a no-op, and it is
//!   marked as not owned). Every failure after a successful open returns
//!   through the same value, so its `Drop` releases the handle on every
//!   path, panics included.
//! - **Buffers.** `FILETIME`, `PROCESS_MEMORY_COUNTERS_EX` and the exit
//!   code are values owned by the calling function, zero-initialised and
//!   passed with their exact sizes.
//! - **Exit.** A process counts as ended when `GetExitCodeProcess` gives a
//!   code other than `STILL_ACTIVE` (259) or `GetProcessTimes` gives a
//!   non-zero exit time; the second catches a process that exited with
//!   code 259 itself.
//! - **Identity.** While the handle is open the process object, and so its
//!   pid, cannot be reused. The caller confirms after opening that the pid
//!   still belongs to the process it expects (the resource monitor checks
//!   the job's process list again), so a pid reused before the open is not
//!   mistaken for it.
//! - **Threads.** `Handle` is neither `Send` nor `Sync` (it holds a raw
//!   pointer); each is used by the thread that opened it. The calls keep
//!   no shared state.
//! - **Version.** `PROCESS_QUERY_LIMITED_INFORMATION` with
//!   `K32GetProcessMemoryInfo` needs Windows 8.1 or later; Sorite supports
//!   Windows 10 and later.
#![allow(unsafe_code)] // Register entry E-06 (ADR 0064).

use std::mem::size_of;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, FILETIME, HANDLE, STILL_ACTIVE,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::{Memory, ProcessUsage, Unavailable, kib};

#[derive(Debug)]
pub(super) struct Handle {
    raw: HANDLE,
    pid: u32,
    /// Opened here, so closed here; the current process's pseudo-handle is
    /// not.
    owned: bool,
}

fn last_error() -> Unavailable {
    match std::io::Error::last_os_error().raw_os_error() {
        // OpenProcess reports a pid that no longer exists as an invalid
        // parameter.
        Some(code) if code == ERROR_INVALID_PARAMETER as i32 => Unavailable::Exited,
        Some(code) if code == ERROR_ACCESS_DENIED as i32 => Unavailable::AccessDenied,
        Some(code) => Unavailable::Failed(code),
        None => Unavailable::Failed(0),
    }
}

fn filetime(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

impl Handle {
    pub(super) fn open(pid: u32) -> Result<Self, Unavailable> {
        if pid == 0 {
            // The idle process: not a process Sorite starts.
            return Err(Unavailable::Exited);
        }
        // SAFETY: plain call with an access mask, a BOOL and a pid; it
        // returns a new handle or null and touches no memory of ours.
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if raw.is_null() {
            return Err(last_error());
        }
        Ok(Self {
            raw,
            pid,
            owned: true,
        })
    }

    pub(super) fn current() -> Self {
        Self {
            // SAFETY: returns the constant pseudo-handle of this process;
            // nothing is opened and nothing needs closing.
            raw: unsafe { GetCurrentProcess() },
            pid: std::process::id(),
            owned: false,
        }
    }

    pub(super) fn read(&self) -> Result<ProcessUsage, Unavailable> {
        let mut code = 0u32;
        // SAFETY: `self.raw` is a live handle this value owns (or the
        // current-process pseudo-handle); `code` is owned here.
        if unsafe { GetExitCodeProcess(self.raw, &raw mut code) } == 0 {
            return Err(last_error());
        }
        // A process may exit with the code 259 (`STILL_ACTIVE`) itself, so
        // the code only proves an exit, never life; the exit time below
        // decides the rest.
        if code != STILL_ACTIVE as u32 {
            return Err(Unavailable::Exited);
        }
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: the handle is live (as above); the four FILETIMEs are
        // owned here and are what the call fills.
        let times = unsafe {
            GetProcessTimes(
                self.raw,
                &raw mut created,
                &raw mut exited,
                &raw mut kernel,
                &raw mut user,
            )
        };
        if times == 0 {
            return Err(last_error());
        }
        // The kernel records an exit time when the process ends and leaves
        // it zero until then (the documentation calls the value undefined
        // for a live process; the buffer is zeroed here, and the platform
        // tests check live processes read as live). A process that exited
        // with code 259 is caught here.
        if filetime(exited) != 0 {
            return Err(Unavailable::Exited);
        }
        // 100-nanosecond intervals.
        let cpu_ns = filetime(kernel)
            .saturating_add(filetime(user))
            .saturating_mul(100);
        let mut counters = PROCESS_MEMORY_COUNTERS_EX {
            cb: 0,
            PageFaultCount: 0,
            PeakWorkingSetSize: 0,
            WorkingSetSize: 0,
            QuotaPeakPagedPoolUsage: 0,
            QuotaPagedPoolUsage: 0,
            QuotaPeakNonPagedPoolUsage: 0,
            QuotaNonPagedPoolUsage: 0,
            PagefileUsage: 0,
            PeakPagefileUsage: 0,
            PrivateUsage: 0,
        };
        let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX>())
            .map_err(|_| Unavailable::Failed(0))?;
        counters.cb = size;
        // SAFETY: the handle is live; `counters` is owned here, `size`
        // bytes long, and the EX structure the size announces (it begins
        // with `PROCESS_MEMORY_COUNTERS`, as the call's pointer type says).
        let memory = unsafe {
            K32GetProcessMemoryInfo(
                self.raw,
                (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
                size,
            )
        };
        // Memory may be refused where times are not: then it is
        // unavailable, and the times still count.
        let memory = if memory == 0 {
            Memory::default()
        } else {
            Memory {
                working_set_kib: u64::try_from(counters.WorkingSetSize).ok().map(kib),
                private_commit_kib: u64::try_from(counters.PrivateUsage).ok().map(kib),
                ..Memory::default()
            }
        };
        Ok(ProcessUsage {
            pid: self.pid,
            parent: None,
            name: String::new(),
            start: filetime(created),
            cpu_ns: Some(cpu_ns),
            threads: None,
            memory,
        })
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: `raw` came from `OpenProcess`, is owned by this value
            // alone and is closed only here, once.
            unsafe { CloseHandle(self.raw) };
        }
    }
}
