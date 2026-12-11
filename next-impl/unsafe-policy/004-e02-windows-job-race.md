# UP-004: E-02, Windows suspended start before job assignment

Review section 1. **Needs the owner's approval of E-02.**

## Requirements

- New leaf crate `ide-sys` (no workspace dependencies; `windows-sys` 0.61 as already locked), module `windows::job`, `#[allow(unsafe_code)]` on that module only.
- `spawn_in_job(&mut Command) -> io::Result<(Child, win32job::Job)>`: add `CREATE_SUSPENDED` to the caller's flags (keep `CREATE_NO_WINDOW`), spawn with `std`, create the kill-on-close job and assign with `win32job`, then resume the one thread of the new process (Toolhelp snapshot filtered by pid, `OpenThread(THREAD_SUSPEND_RESUME)`, `ResumeThread`, close handles). Exactly one thread must match; otherwise kill and fail.
- Any failure after spawn kills the suspended child and reaps it; no handle leaks on any path.
- `ide-process` `platform.rs` (Windows `prepare`/`adopt`) uses it; behaviour elsewhere unchanged. Confirm the job does not allow breakaway and document it.
- Docs: process supervision limits and ADR 0012 updated; register E-02 Approved with date.
- Follow-up note (not this package): the terminal path through `portable-pty` keeps the race; raise a creation-flags hook upstream.

## Tests (windows-latest)

- Guarantee: a test helper that starts a grandchild as its first action; 500 iterations; after closing the job no grandchild survives (compare with the old path, which should show escapes or at least cannot be proven safe).
- Failure paths: assignment refused (child already in a job that forbids nesting, where reproducible), resume failure injected through a test seam; child never runs user code in either.
- Cleanup: process handle and thread counts (read safely through PowerShell `Get-Process`) stable over 1,000 spawns; no `unsafe` in tests.
- Concurrency: spawns from 8 threads.
- Advisory: spawn latency before and after on CI and, when available, real hardware.
