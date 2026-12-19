//! Register entry E-02 (ADR 0064, ADR 0102 section 4): start a Windows
//! process so that it is inside its job object before it runs a single
//! instruction, so neither it nor its descendants can run outside the
//! job. This closes the window against the child itself and against
//! processes that do not interfere; a hostile process of the same user
//! that resumes the child before its assignment is detected (the start
//! fails and the child is killed) but a grandchild it started in that
//! instant is not (ADR 0102 section 4, residuals).
//!
//! [`spawn_suspended`] starts the program with `CREATE_SUSPENDED` added to
//! the given creation flags, which replace any the command had (pass
//! `CREATE_NO_WINDOW` to keep it), lets the caller assign it to its job,
//! then resumes its only thread. Every failure after the start, and a
//! panic in the caller's assignment, kills the suspended process and
//! waits for it. The command keeps `CREATE_SUSPENDED` afterwards: do not
//! reuse it. Elsewhere than Windows it reports `Unsupported`.
//!
//! Approved in principle only: not depended on by any crate until the
//! owner approves E-02; tests reach it through the test-only hook
//! `ide_process::set_suspended_spawner` (feature `test-hooks`).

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
