//! macOS process accounting through `libproc` (register entry E-06).
//!
//! # Safety
//!
//! - **Operations.** Only `proc_listchildpids`, `proc_pidinfo` with the
//!   `PROC_PIDTBSDINFO` and `PROC_PIDTASKINFO` flavours, `proc_pid_rusage`
//!   with `RUSAGE_INFO_V2`, `mach_timebase_info`, and `__error` only to
//!   clear and read this thread's `errno` around `proc_listchildpids`. Each fills a buffer
//!   that this module owns; none changes or signals a process, and none
//!   reads another process's memory (the kernel copies out its own
//!   accounting).
//! - **Buffers.** Every buffer is a zero-initialised, properly aligned Rust
//!   value or `Vec<c_int>` owned by the calling function, passed with its
//!   exact size in bytes; the kernel writes at most that many bytes. Only
//!   three concrete structures are zero-initialised (`proc_bsdinfo`,
//!   `proc_taskinfo`, `rusage_info_v2`), each in its own typed wrapper:
//!   plain integers and arrays, valid for every bit pattern, so a partially
//!   written buffer is still a valid value; the returned byte count is
//!   checked before a structure is trusted. There is no generic helper, so
//!   no other type can be zero-initialised here by mistake.
//! - **Child lists.** `proc_listchildpids` returns a count of pids, and 0
//!   both for "no children" and for a failed call (libproc turns the
//!   kernel's error into 0 and leaves the reason in `errno`). [`children`]
//!   sets this thread's `errno` to 0 just before the call and reads it
//!   just after, with nothing in between: 0 pids with `errno` still 0 is
//!   an empty list; 0 pids with `errno` set is a failure. A full buffer
//!   is reported as possibly cut. A parent that does not exist also gives
//!   0 with `errno` 0 (the kernel filters its process list by parent), so
//!   the parent must exist and be the same process before and after, or
//!   the answer is not trusted.
//! - **Ended processes.** `PROC_PIDTBSDINFO` is asked with `arg` 0, so the
//!   kernel does not look up zombies (xnu `proc_pidinfo` looks for them
//!   only when `arg` is set): a process that has ended but is not yet
//!   reaped answers `ESRCH` and reads as [`Unavailable::Exited`].
//! - **errno.** `__error` returns the address of the calling thread's
//!   `errno`; it is used only inside [`with_errno`], never stored or
//!   passed on, so it cannot reach another thread.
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

/// `proc_pidinfo(pid, flavor)` into `size` bytes at `buffer`; refused
/// unless exactly `size` bytes came back.
///
/// # Safety
///
/// `buffer` must point to `size` writable bytes of a value of the
/// structure `flavor` describes, valid for every bit pattern.
unsafe fn pidinfo_into(
    pid: c_int,
    flavor: c_int,
    buffer: *mut c_void,
    size: usize,
) -> Result<(), Unavailable> {
    let size = c_int::try_from(size).map_err(|_| Unavailable::Failed(0))?;
    // SAFETY: the caller guarantees `buffer` is `size` writable bytes; the
    // kernel writes at most `size` bytes into it.
    let written = unsafe { libc::proc_pidinfo(pid, flavor, 0, buffer, size) };
    if written <= 0 {
        return Err(last_error());
    }
    if written != size {
        // A short answer means the structure is not what was asked for.
        return Err(Unavailable::Failed(0));
    }
    Ok(())
}

/// `PROC_PIDTBSDINFO`: parent, start time and name.
fn bsd_info(pid: c_int) -> Result<libc::proc_bsdinfo, Unavailable> {
    // SAFETY: `proc_bsdinfo` is integers and byte arrays only; all-zero
    // bytes are a valid value.
    let mut info: libc::proc_bsdinfo = unsafe { zeroed() };
    // SAFETY: `info` is owned here, aligned, `size_of` bytes long, and the
    // structure `PROC_PIDTBSDINFO` writes.
    unsafe {
        pidinfo_into(
            pid,
            libc::PROC_PIDTBSDINFO,
            (&raw mut info).cast::<c_void>(),
            size_of::<libc::proc_bsdinfo>(),
        )
    }?;
    Ok(info)
}

/// `PROC_PIDTASKINFO`: the thread count.
fn task_info(pid: c_int) -> Result<libc::proc_taskinfo, Unavailable> {
    // SAFETY: `proc_taskinfo` is integers only; all-zero bytes are a
    // valid value.
    let mut info: libc::proc_taskinfo = unsafe { zeroed() };
    // SAFETY: `info` is owned here, aligned, `size_of` bytes long, and the
    // structure `PROC_PIDTASKINFO` writes.
    unsafe {
        pidinfo_into(
            pid,
            libc::PROC_PIDTASKINFO,
            (&raw mut info).cast::<c_void>(),
            size_of::<libc::proc_taskinfo>(),
        )
    }?;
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
    let before = bsd_info(p)?;
    let usage = rusage(p)?;
    // Threads need the task's information, which may be refused where the
    // other figures are not; then threads are unavailable, not an error.
    let task = task_info(p).ok();
    let after = bsd_info(p)?;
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

/// Run `call` with this thread's `errno` cleared first, and return its
/// result with the `errno` it left, read straight after it.
fn with_errno<R>(call: impl FnOnce() -> R) -> (R, c_int) {
    // SAFETY: `__error` takes nothing and returns the address of this
    // thread's `errno`, valid for the thread's lifetime.
    let errno: *mut c_int = unsafe { libc::__error() };
    // SAFETY: `errno` is this thread's own, live, aligned `c_int`; it is
    // used only here, on this thread, and not kept.
    unsafe { errno.write(0) };
    let result = call();
    // SAFETY: as above; read straight after the call.
    let left = unsafe { errno.read() };
    (result, left)
}

/// `proc_listchildpids(p)` into the first `bytes` bytes of `buffer`, told
/// apart from a failure: the number of pids written, or the error.
///
/// libproc returns 0 both for "no children" and for a failed call (it
/// turns the kernel's `-1` into 0 and leaves the reason in `errno`), so
/// this thread's `errno` is cleared just before the call and read just
/// after it: 0 pids with `errno` still 0 is a genuine empty list, 0 pids
/// with `errno` set is a failure. A parent that does not exist also gives
/// 0 with `errno` 0 (the kernel only filters its process list by parent),
/// which is why [`children`] checks the parent before and after.
///
/// `bytes` may be less than the buffer (tests use that to make the kernel
/// refuse a buffer too small for one pid), never more.
fn list_children(p: c_int, buffer: &mut [c_int], bytes: usize) -> Result<usize, Unavailable> {
    let bytes = bytes.min(size_of_val(buffer));
    let size = c_int::try_from(bytes).map_err(|_| Unavailable::Failed(0))?;
    let ptr = buffer.as_mut_ptr().cast::<c_void>();
    // SAFETY: `buffer` is borrowed mutably for the call and at least
    // `size` bytes long; the kernel writes at most `size` bytes of pids.
    let (count, errno) = with_errno(|| unsafe { libc::proc_listchildpids(p, ptr, size) });
    child_count(count, errno)
}

/// The answer of `proc_listchildpids` with the `errno` it left.
fn child_count(count: c_int, errno: c_int) -> Result<usize, Unavailable> {
    if count < 0 || (count == 0 && errno != 0) {
        return Err(match errno {
            libc::ESRCH => Unavailable::Exited,
            libc::EPERM | libc::EACCES => Unavailable::AccessDenied,
            code => Unavailable::Failed(code),
        });
    }
    // `count` is a number of pids (libproc divides the kernel's byte count
    // by the size of a pid).
    Ok(usize::try_from(count).unwrap_or(0))
}

pub(super) fn children(pid: u32, limit: usize) -> Result<(Vec<u32>, bool), Unavailable> {
    let p = pid_arg(pid)?;
    // The parent must exist before and be the same process after, or an
    // empty answer could mean "gone" rather than "no children".
    let parent = start_of(&bsd_info(p)?);
    // One slot more than asked for tells whether more exist.
    let slots = limit.saturating_add(1).min(64 * 1024);
    let mut buffer: Vec<c_int> = vec![0; slots];
    let bytes = slots * size_of::<c_int>();
    let count = list_children(p, &mut buffer, bytes)?;
    if start_of(&bsd_info(p)?) != parent {
        return Err(Unavailable::Exited);
    }
    // A full buffer may have been cut short.
    let filled = count.min(slots);
    let mut pids: Vec<u32> = buffer[..filled]
        .iter()
        .filter_map(|p| u32::try_from(*p).ok())
        .filter(|p| *p != 0)
        .collect();
    let more = pids.len() > limit || count >= slots;
    pids.truncate(limit);
    Ok((pids, more))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errno_is_cleared_before_the_call_and_read_straight_after() {
        // A failed call leaves its reason; a stale value never leaks into
        // the next call's answer.
        let (written, errno) = with_errno(|| bsd_info(-5).err());
        assert!(written.is_some());
        assert_ne!(errno, 0);
        let (_, errno) = with_errno(|| 0);
        assert_eq!(errno, 0, "cleared before the call");
    }

    /// The failure and the genuine empty list both come back from libproc
    /// as 0 pids; only `errno` tells them apart, and they must stay apart.
    #[test]
    fn a_failed_child_listing_is_an_error_and_an_empty_one_is_empty() {
        let own = pid_arg(std::process::id()).unwrap();
        let mut buffer = [0 as c_int; 8];
        // A real kernel failure: a buffer too small for one pid is refused
        // with ENOMEM (xnu `proc_listpids`), which libproc returns as 0.
        // Left `errno` from an earlier failure must not decide it either
        // way, so leave one first.
        let _ = bsd_info(-5);
        assert_eq!(
            list_children(own, &mut buffer, 2),
            Err(Unavailable::Failed(libc::ENOMEM)),
            "a refused listing is a failure, never an empty list"
        );
        // A genuine empty list, right after that failure: a fresh child
        // that has started no process of its own.
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let p = pid_arg(child.id()).unwrap();
        let _ = bsd_info(-5); // errno set before the call again
        let bytes = size_of_val(&buffer);
        let empty = list_children(p, &mut buffer, bytes);
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(empty, Ok(0), "no children is an empty list, not an error");
        // The mapping itself, for each kind of answer.
        assert_eq!(child_count(0, 0), Ok(0));
        assert_eq!(child_count(3, 0), Ok(3));
        assert_eq!(child_count(3, libc::EINTR), Ok(3), "pids came back");
        assert_eq!(child_count(0, libc::ESRCH), Err(Unavailable::Exited));
        assert_eq!(child_count(0, libc::EPERM), Err(Unavailable::AccessDenied));
        assert_eq!(
            child_count(0, libc::ENOMEM),
            Err(Unavailable::Failed(libc::ENOMEM))
        );
        assert_eq!(child_count(-1, 0), Err(Unavailable::Failed(0)));
    }
}
