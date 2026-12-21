//! Register entry E-07 (ADR 0064, ADR 0102): mark every descriptor from 3
//! up close-on-exec in Sorite's agent supervisor, so descriptors Sorite
//! inherited from whatever started it never reach an agent's processes.
//!
//! [`mark_inherited_close_on_exec`] takes no arguments and does one thing:
//! `close_range(3, ~0, CLOSE_RANGE_CLOEXEC)` on Linux 5.11 and later. It
//! closes nothing, so no descriptor a Rust object owns changes meaning.
//! Older kernels (`ENOSYS`, `EINVAL`), seccomp filters (`EPERM`,
//! `ENOSYS`) and other systems report an error; the supervisor then relies
//! on its verification, which refuses the workload if anything inherited
//! is left. There is deliberately no range, flag or descriptor parameter:
//! this is not a general descriptor API.
//!
//! Only `ide-process` may depend on this crate and only its agent
//! supervisor may call it (`unsafe-exceptions.toml`, `unsafe_check.py`).

#[cfg(target_os = "linux")]
mod linux;

use std::io;

/// Mark every open descriptor from 3 up close-on-exec. Errors where the
/// kernel lacks `close_range` with `CLOSE_RANGE_CLOEXEC`, where a seccomp
/// filter blocks it, and on every system but Linux (`Unsupported`).
pub fn mark_inherited_close_on_exec() -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        linux::mark_inherited_close_on_exec()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "close_range is Linux-only",
        ))
    }
}
