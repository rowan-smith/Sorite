//! macOS process accounting through `libproc` (register entry E-06).
//!
//! # Safety
//!
//! - **Operations.** Only `proc_listchildpids`, `proc_pidinfo` with the
//!   `PROC_PIDTBSDINFO` and `PROC_PIDTASKINFO` flavours, `proc_pid_rusage`
//!   with `RUSAGE_INFO_V2`, and `mach_timebase_info`. Each fills a buffer
//!   that this module owns; none changes or signals a process, and none
//!   reads another process's memory (the kernel copies out its own
//!   accounting).
//! - **Buffers.** Every buffer is a zero-initialised, properly aligned Rust
//!   value or `Vec<c_int>` owned by the calling function, passed with its
//!   exact size in bytes; the kernel writes at most that many bytes. The
//!   structures are plain integers and arrays, valid for every bit
//!   pattern, so a partially written buffer is still a valid value; the
//!   returned byte count is checked before a structure is trusted.
//! - **Ownership.** No call returns memory or a resource to release: there
//!   is nothing to free on any path.
//! - **Identity.** A pid can be reused between calls. [`read`] reads the
//!   start time before and after the other figures and reports
//!   [`Unavailable::Exited`] when it changed.
//! - **Threads.** The calls are thread-safe system calls with no shared
//!   state; the timebase is read once into a `OnceLock`.
//! - **Version.** `proc_pid_rusage` with `RUSAGE_INFO_V2` exists since
//!   macOS 10.9; Sorite supports macOS 12 and later.
#![allow(unsafe_code)] // Register entry E-06 (ADR 0064).

use std::ffi::{c_int, c_void};
use std::mem::{size_of, zeroed};
use std::sync::OnceLock;

use super::{Memory, ProcessUsage, Unavailable, kib};

fn last_error() -> Unavailable {
    match std::io::Error::last_os_error().raw_os_error() {
        Some(libc::ESRCH) => Unavailable::Exited,
        Some(libc::EPERM | libc::EACCES) => Unavailable::AccessDenied,
        Some(code) => Unavailable::Failed(code),
        None => Unavailable::Failed(0),
    }
}

fn pid_arg(pid: u32) -> Result<c_int, Unavailable> {
    // Pid 0 is the kernel; pids beyond `c_int` do not exist.
    c_int::try_from(pid)
        .ok()
        .filter(|p| *p > 0)
        .ok_or(Unavailable::Exited)
}

/// Fill `T` with `proc_pidinfo(pid, flavor)`.
fn pidinfo<T: Copy>(pid: c_int, flavor: c_int) -> Result<T, Unavailable> {
    // SAFETY: `T` is one of the libc structures named in the module docs:
    // plain integers and arrays, for which all-zero bytes are valid.
    let mut info: T = unsafe { zeroed() };
    let size = c_int::try_from(size_of::<T>()).map_err(|_| Unavailable::Failed(0))?;
    // SAFETY: the buffer is `info`, owned here, `size` bytes long and
    // aligned for `T`; the kernel writes at most `size` bytes into it.
    let written =
        unsafe { libc::proc_pidinfo(pid, flavor, 0, (&raw mut info).cast::<c_void>(), size) };
    if written <= 0 {
        return Err(last_error());
    }
    if written != size {
        // A short answer means the structure is not what was asked for.
        return Err(Unavailable::Failed(0));
    }
    Ok(info)
}

fn rusage(pid: c_int) -> Result<libc::rusage_info_v2, Unavailable> {
    // SAFETY: `rusage_info_v2` is plain integers and a byte array; all-zero
    // bytes are a valid value.
    let mut info: libc::rusage_info_v2 = unsafe { zeroed() };
    // `proc_pid_rusage` declares its buffer as `rusage_info_t *` (a pointer
    // to `void *`) but writes the structure for the flavour asked for.
    let buffer = (&raw mut info).cast::<libc::rusage_info_t>();
    // SAFETY: `buffer` points at `info`, owned here and large enough for
    // the `RUSAGE_INFO_V2` structure the call writes.
    let result = unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, buffer) };
    if result != 0 {
        return Err(last_error());
    }
    Ok(info)
}

/// Nanoseconds per Mach absolute-time unit, as (numerator, denominator):
/// CPU times in `rusage_info` are in these units (1/1 on Intel, 125/3 on
/// Apple silicon).
fn timebase() -> Option<(u64, u64)> {
    static TIMEBASE: OnceLock<Option<(u64, u64)>> = OnceLock::new();
    *TIMEBASE.get_or_init(read_timebase)
}

// libc marks the call and its structure deprecated in favour of the
// `mach2` crate, which declares the same call; one more dependency for one
// call is not worth it.
#[allow(deprecated)]
fn read_timebase() -> Option<(u64, u64)> {
    let mut info = libc::mach_timebase_info { numer: 0, denom: 0 };
    // SAFETY: `info` is owned here and is the structure the call fills.
    let status = unsafe { libc::mach_timebase_info(&raw mut info) };
    (status == 0 && info.denom != 0).then(|| (u64::from(info.numer), u64::from(info.denom)))
}

fn to_ns(units: u64) -> Option<u64> {
    let (numer, denom) = timebase()?;
    u64::try_from(u128::from(units) * u128::from(numer) / u128::from(denom)).ok()
}

fn start_of(bsd: &libc::proc_bsdinfo) -> u64 {
    bsd.pbi_start_tvsec
        .saturating_mul(1_000_000)
        .saturating_add(bsd.pbi_start_tvusec)
}

fn name_of(bsd: &libc::proc_bsdinfo) -> String {
    let bytes = |chars: &[libc::c_char]| -> Vec<u8> {
        chars
            .iter()
            .map(|c| c.to_ne_bytes()[0])
            .take_while(|b| *b != 0)
            .collect()
    };
    let name = bytes(&bsd.pbi_name);
    let name = if name.is_empty() {
        bytes(&bsd.pbi_comm)
    } else {
        name
    };
    String::from_utf8_lossy(&name).into_owned()
}

pub(super) fn read(pid: u32) -> Result<ProcessUsage, Unavailable> {
    let p = pid_arg(pid)?;
    let before: libc::proc_bsdinfo = pidinfo(p, libc::PROC_PIDTBSDINFO)?;
    let usage = rusage(p)?;
    // Threads need the task's information, which may be refused where the
    // other figures are not; then threads are unavailable, not an error.
    let task: Option<libc::proc_taskinfo> = pidinfo(p, libc::PROC_PIDTASKINFO).ok();
    let after: libc::proc_bsdinfo = pidinfo(p, libc::PROC_PIDTBSDINFO)?;
    let start = start_of(&before);
    if start_of(&after) != start || after.pbi_pid != before.pbi_pid {
        return Err(Unavailable::Exited);
    }
    Ok(ProcessUsage {
        pid,
        parent: (before.pbi_ppid != 0).then_some(before.pbi_ppid),
        name: name_of(&before),
        start,
        cpu_ns: to_ns(usage.ri_user_time.saturating_add(usage.ri_system_time)),
        threads: task.and_then(|t| u32::try_from(t.pti_threadnum).ok()),
        memory: Memory {
            resident_kib: Some(kib(usage.ri_resident_size)),
            phys_footprint_kib: Some(kib(usage.ri_phys_footprint)),
            working_set_kib: None,
            private_commit_kib: None,
        },
    })
}

pub(super) fn children(pid: u32, limit: usize) -> Result<(Vec<u32>, bool), Unavailable> {
    let p = pid_arg(pid)?;
    // One slot more than asked for tells whether more exist.
    let slots = limit.saturating_add(1).min(64 * 1024);
    let mut buffer: Vec<c_int> = vec![0; slots];
    let bytes = c_int::try_from(slots * size_of::<c_int>()).map_err(|_| Unavailable::Failed(0))?;
    // SAFETY: `buffer` is owned here and `bytes` long; the kernel writes at
    // most that many bytes of pids into it.
    let count = unsafe { libc::proc_listchildpids(p, buffer.as_mut_ptr().cast::<c_void>(), bytes) };
    if count < 0 {
        return Err(last_error());
    }
    // Releases differ on whether the result counts pids or bytes; unused
    // slots stay zero either way and are dropped.
    let filled = usize::try_from(count).unwrap_or(0).min(slots);
    let mut pids: Vec<u32> = buffer[..filled]
        .iter()
        .filter_map(|p| u32::try_from(*p).ok())
        .filter(|p| *p != 0)
        .collect();
    let more = pids.len() > limit;
    pids.truncate(limit);
    Ok((pids, more))
}
