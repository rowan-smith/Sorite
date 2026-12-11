# UP-004: E-02, Windows suspended start before job assignment

**Approved in principle 2026-12-11, subject to implementation and an independent soundness review.** Runs alongside Phase 3 hardening, after UP-002. Code may be written and tested on the branch; it becomes the product path only when the review passes and the owner confirms the entry as Approved. Review section 1.

## Requirements

- New leaf crate `ide-sys` (no workspace dependencies; `windows-sys` 0.61 as already locked), module `windows::job`, `#[allow(unsafe_code)]` on that module only. Approved operations only: `CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD)`, `Thread32First`, `Thread32Next`, `OpenThread(THREAD_SUSPEND_RESUME)`, `ResumeThread`, `CloseHandle`. Anything more needs the owner's approval first.
- `spawn_in_job(&mut Command) -> io::Result<(Child, win32job::Job)>`: add `CREATE_SUSPENDED` to the caller's existing flags without dropping any, spawn with `std`, create the kill-on-close job and assign with `win32job`, then resume the one thread of the new process.
- Any failure after spawn kills the suspended child and reaps it; no handle leaks on any path.
- `ide-process` `platform.rs` (Windows) uses it; the existing spawn-then-assign path stays compiled and tested as the fallback for suspension (ADR 0064 section 9). Confirm the job does not allow breakaway and document it.
- Docs: process supervision limits and ADR 0012; register E-02 status.
- **Explicit follow-up, not this package:** terminals spawned by `portable-pty` keep the race; record it in the limitations and raise a creation-flags hook upstream.

## Validation required by the owner (windows-latest)

- **Thread identity:** exactly one thread in the snapshot belongs to the child's pid; anything else (zero, two) kills the child and fails. The child handle held by `Child` keeps the pid from reuse; test that the resumed thread belongs to that process.
- **Creation flags preserved:** a caller's `CREATE_NO_WINDOW` and other flags survive (GUI-parent console test from the console-window fix still passes); `CREATE_SUSPENDED` never leaks to callers that did not go through `spawn_in_job`.
- **Suspension counts:** `ResumeThread` must return 1 (suspended exactly once, now running); any other value is an error path with cleanup.
- **Nested job objects:** Sorite itself inside a job (CI runner, Windows Terminal, a test harness job without breakaway) still assigns and contains the child.
- **Failure cleanup:** assignment refused, snapshot or open failing, resume failing (test seams); the child never runs its own code and leaves no process or handle.
- **Parent dying during creation:** kill the parent between spawn and resume (test harness parent process); show what happens to the suspended child. If it can be left behind, document the window and add a mitigation (for example a supervisor job around Sorite's own children created before spawn), or record it as an accepted limit for the owner.
- **Guarantee:** a helper that starts a grandchild as its first action; 500 iterations; after closing the job no grandchild survives. Not claimed until this passes.
- **Cleanup counts:** process handle and thread counts (read safely through PowerShell `Get-Process`) stable over 1,000 spawns; no `unsafe` in tests.
- **Concurrency:** spawns from 8 threads.
- Advisory: spawn latency before and after (CI and, when available, real hardware).

## Soundness review

A reviewer who did not write the module reads every `unsafe` block against its `SAFETY` comment and the module `# Safety` section, and the validation results; recorded in the ledger. Then ask the owner to confirm E-02 as Approved.
