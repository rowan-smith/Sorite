//! # Safety
//!
//! One unsafe operation: `libc::syscall(SYS_close_range, 3, u32::MAX,
//! CLOSE_RANGE_CLOEXEC)`.
//!
//! - **What it does.** With `CLOSE_RANGE_CLOEXEC` the kernel only sets the
//!   close-on-exec flag on every open descriptor in `[3, u32::MAX]`
//!   (`close_range(2)`). It closes, duplicates and renumbers nothing, so
//!   no `OwnedFd`, `File`, socket or other Rust object can come to refer to
//!   a different open file, and no descriptor is freed for reuse. The call
//!   is therefore sound from any thread at any time; it is made once, by
//!   the supervisor, before any thread exists.
//! - **Arguments.** Integers only: no pointers, buffers or lifetimes.
//!   `syscall(2)` reads every argument as a `long`, so each value is passed
//!   as `c_long` with `as`: on 64-bit targets the values are unchanged; on
//!   32-bit targets `u32::MAX` becomes -1, the same bits, which the kernel
//!   reads back as `~0u`. The kernel narrows each to the `unsigned int`
//!   parameters of `close_range`. The syscall number is `libc::SYS_close_range` for
//!   the target architecture, never a literal.
//! - **Return and errno.** `syscall` returns `-1` with `errno` set on
//!   failure; `errno` is read once, at once, with
//!   `io::Error::last_os_error` on the same thread.
//! - **Signals and reentrancy.** No handler, no allocation, no lock.
//! - **Minimum version.** Linux 5.9 for `close_range`, 5.11 for
//!   `CLOSE_RANGE_CLOEXEC`. Earlier kernels return `ENOSYS` or `EINVAL`;
//!   a seccomp filter may return `EPERM` or `ENOSYS`. Each is reported as
//!   an error and nothing else happens (the caller fails closed).
//! - **Raw syscall, not glibc's wrapper.** `close_range` reached glibc
//!   only in 2.34 and is not in every musl; the syscall needs neither.

#![allow(unsafe_code)] // Register entry E-07 (ADR 0064).

use std::io;

/// The first descriptor marked: 0, 1 and 2 are the standard streams a
/// child is meant to get.
const FIRST: libc::c_uint = 3;
/// The last descriptor marked: all of them.
const LAST: libc::c_uint = libc::c_uint::MAX;

pub(crate) fn mark_inherited_close_on_exec() -> io::Result<()> {
    // SAFETY: integer arguments only; CLOSE_RANGE_CLOEXEC sets a flag on
    // open descriptors and closes none, so no Rust-owned descriptor is
    // invalidated (module `# Safety`).
    let result = unsafe {
        libc::syscall(
            libc::SYS_close_range,
            FIRST as libc::c_long,
            LAST as libc::c_long,
            libc::CLOSE_RANGE_CLOEXEC as libc::c_long,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsRawFd;

    fn cloexec(fd: i32) -> bool {
        let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{fd}")).unwrap();
        let flags = info
            .lines()
            .find_map(|l| l.strip_prefix("flags:"))
            .map(|v| u32::from_str_radix(v.trim(), 8).unwrap())
            .unwrap();
        flags & 0o2_000_000 != 0
    }

    /// Run in a child process (this test binary again), because the call
    /// marks every descriptor of the process it runs in.
    #[test]
    fn descriptors_from_3_up_become_close_on_exec_and_stay_open() {
        if std::env::var_os("IDE_SYS_FD_CHILD").is_some() {
            return;
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "linux::tests::child",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("IDE_SYS_FD_CHILD", "1")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            text.contains("CHILD OK") || text.contains("CHILD UNSUPPORTED"),
            "{text}"
        );
    }

    #[test]
    fn child() {
        if std::env::var_os("IDE_SYS_FD_CHILD").is_none() {
            return;
        }
        let (r, w) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::empty()).unwrap();
        assert!(!cloexec(r.as_raw_fd()) && !cloexec(w.as_raw_fd()));
        match super::mark_inherited_close_on_exec() {
            Ok(()) => {
                // Marked, not closed: both ends still work.
                assert!(cloexec(r.as_raw_fd()) && cloexec(w.as_raw_fd()));
                rustix::io::write(&w, b"x").unwrap();
                let mut buf = [0u8; 1];
                rustix::io::read(&r, &mut buf).unwrap();
                assert_eq!(&buf, b"x");
                // The standard streams keep their flags.
                for fd in 0..3 {
                    assert!(!cloexec(fd), "descriptor {fd}");
                }
                println!("CHILD OK");
            }
            Err(e) => {
                // Kernels before 5.11 or a seccomp filter: reported, and
                // nothing changed.
                let code = e.raw_os_error();
                assert!(
                    matches!(code, Some(libc::ENOSYS | libc::EINVAL | libc::EPERM)),
                    "{e}"
                );
                assert!(!cloexec(r.as_raw_fd()));
                println!("CHILD UNSUPPORTED {e}");
            }
        }
    }
}
