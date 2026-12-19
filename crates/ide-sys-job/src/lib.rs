//! Register entry E-02 (ADR 0064, ADR 0102 section 4): start a Windows
//! process so that it is inside its job object before it runs a single
//! instruction, so no descendant can be created outside the job.
//!
//! [`spawn_suspended`] starts the program with `CREATE_SUSPENDED` added to
//! the caller's creation flags (`CREATE_NO_WINDOW` kept), lets the caller
//! assign it to its job, then resumes its only thread. Every failure after
//! the start kills the suspended process (it never ran) and waits for it.
//! Elsewhere than Windows it reports `Unsupported`.
//!
//! Approved in principle only: not depended on by any crate until the
//! owner approves E-02; tests reach it through
//! `ide_process::set_suspended_spawner`.

#[cfg(windows)]
mod windows;

use std::io;
use std::process::{Child, Command};

/// Start `command` suspended with `flags` (plus `CREATE_SUSPENDED`), call
/// `assign` with the child before it runs, then resume it. The child is
/// killed and reaped when any step fails.
pub fn spawn_suspended(
    command: &mut Command,
    flags: u32,
    assign: &mut dyn FnMut(&Child) -> io::Result<()>,
) -> io::Result<Child> {
    #[cfg(windows)]
    {
        windows::spawn_suspended(command, flags, assign)
    }
    #[cfg(not(windows))]
    {
        let _ = (command, flags, assign);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "a suspended start is only implemented on Windows",
        ))
    }
}
