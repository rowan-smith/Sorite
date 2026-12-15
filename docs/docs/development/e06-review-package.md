# E-06 final review package

**For the independent soundness review and the owner's final approval of [E-06](./unsafe-exceptions.md#e-06-read-only-process-accounting-ide-sys).** Status: approved in principle under [ADR 0064](../adr/0064-unsafe-rust-exception-policy.md); not used by any product build. Nothing here enables it. Prepared 2026-12-15 for the Phase 3 036 checkpoint.

## Exact source

The code under review has not changed since commit `35b0f586` (the follow-up review corrections). Blob hashes, as `git hash-object` gives them, so a reviewer can confirm they read the same bytes:

| File | Blob | Lines | `unsafe` blocks |
|---|---|---|---|
| `crates/ide-sys/src/process_metrics/macos.rs` | `c414ccc6cffded650160e2851d53b544869d7e5b` | 297 | 1 `unsafe fn` (`pidinfo_into`) and 13 blocks |
| `crates/ide-sys/src/process_metrics/windows.rs` | `3da21038f623a795f135593ab023d181fe019022` | 222 | 6 blocks |
| `crates/ide-sys/src/process_metrics/mod.rs` (safe interface, no `unsafe`) | `7403deb4ad101c1cf218ec66a5f246e9f698c0ac` | 187 | 0 |
| `crates/ide-sys/src/lib.rs` (lint gates) | `39a8e6bbcba3e72b24a1b15c0b1fd76c462d675d` | 15 | 0 |
| `crates/ide-sys/tests/process_metrics.rs` | `31757b583a3f92390ede080a6dc5b4445eff83ab` | 458 | 0 |
| `crates/ide-sys/Cargo.toml` | `b6d67be31eff6a6f5d5f4659339fe5852667206c` | 41 | — |

History: `80f38985` (first implementation), `5bf25f9f` (preliminary review corrections), `35b0f586` (follow-up corrections). Review with `git diff 80f38985~1 35b0f586 -- crates/ide-sys` or read the files at `35b0f586`.

## Operation allowlist

Exactly the operations in `unsafe-exceptions.toml` (entry `E-06`); `tools/ci/unsafe_check.py` fails CI if any `unsafe` block in these modules calls anything else, or if `unsafe` appears in a module the register does not list.

| Platform | Operation | Used for | Arguments allowed |
|---|---|---|---|
| macOS | `proc_pidinfo` | process identity and task figures | `PROC_PIDTBSDINFO`, `PROC_PIDTASKINFO` only, into owned zeroed structs of exact size |
| macOS | `proc_pid_rusage` | physical footprint | `RUSAGE_INFO_V2` only |
| macOS | `proc_listchildpids` | children of a process | owned `Vec<pid_t>` with its byte size; a null-buffer probe for the count |
| macOS | `mach_timebase_info` | converting Mach ticks to nanoseconds | read once |
| macOS | `__error` | clear and read this thread's `errno` around `proc_listchildpids` | nothing else |
| Windows | `OpenProcess` | a handle to read through | `PROCESS_QUERY_LIMITED_INFORMATION \| SYNCHRONIZE` only, no inheritance |
| Windows | `GetCurrentProcess` | Sorite's own figures | pseudo-handle, never closed |
| Windows | `GetProcessTimes` | start time and CPU | four owned `FILETIME`s |
| Windows | `K32GetProcessMemoryInfo` | working set and private commit | owned `PROCESS_MEMORY_COUNTERS_EX` with its size |
| Windows | `WaitForSingleObject` | whether the process ended | zero timeout only |
| Windows | `CloseHandle` | release | once, in `Drop`, owned handles only |

Removed with the follow-up review: `GetExitCodeProcess`. Nothing changes, signals, suspends, terminates or reads the memory of another process.

## Invariants

1. **Memory.** Every buffer is an owned value, zeroed before the call and passed with its exact size; the size the call reports is checked before any field is read. No generic zero-initialisation (concrete `bsd_info` and `task_info` wrappers over one private `unsafe fn` with a written contract).
2. **Handles.** A Windows handle is owned by `Process`, opened with the minimum rights, closed exactly once in `Drop` on every path; the current-process pseudo-handle is never closed. No pointer or handle leaves the crate.
3. **Identity.** macOS reads the start time before and after the other figures and reports `Exited` if it changed (pid reuse). Windows reads through a handle, which pins the pid; the integration must confirm the pid is still a member of the job it expects after opening (requirement 5 of the preliminary review).
4. **Exit.** Windows: `WaitForSingleObject(handle, 0)` before and after the figures; `WAIT_OBJECT_0` is ended, `WAIT_TIMEOUT` running, `WAIT_FAILED` an error with its code, anything else a failure. Neither exit code nor exit time is used. macOS: an exit, a changed parent or a changed start time is a new or ended process.
5. **Child lists.** `errno` is cleared just before `proc_listchildpids` and read just after; 0 pids with `errno` set is an error, 0 with `errno` 0 a genuine empty list; a full buffer is reported as possibly cut; an ended parent is an error, never an empty tree. The list is bounded by the caller's limit.
6. **Semantics.** Each platform's measures are named for what they are (`resident_kib`, `phys_footprint_kib`, `working_set_kib`, `private_commit_kib`); none is reported as PSS, a missing measure is `None`, never zero.
7. **Containment.** The rest of the workspace keeps `unsafe_code = "forbid"`. `ide-sys` is not a dependency of any product crate while the entry is approved in principle; `unsafe_check.py` fails CI if one is added.

## Failure handling

Every call returns `Result<ProcessUsage, Unavailable>`:

| Result | When | What the monitor shows (once enabled) |
|---|---|---|
| `Exited` | no such process, pid reused during the read, process ended (before or during the read) | the row goes; never a reading taken after the end |
| `AccessDenied` | another user's process, a protected process (launchd, System) | "unavailable: access denied", never zero |
| `Unsupported` | Linux and other platforms (Linux reads `/proc` safely) | — |
| `Failed(code)` | any other system error, with its code | "unavailable" with the code; the sample is marked incomplete, never summed |

## Platform tests

`crates/ide-sys/tests/process_metrics.rs`, run on macOS and Windows in every CI tier that runs Rust tests:

| Test | Platforms | Checks |
|---|---|---|
| `this_process_reads_with_macos_measures_only` / `..._windows_...` | each | only that platform's measures are present |
| `a_child_is_listed_read_and_reported_ended` / `a_child_is_read_through_its_handle_and_reported_ended` | each | a child is found, read, and reads as ended after it exits |
| `a_process_that_exited_with_code_259_reads_as_ended` | Windows | an exit code equal to `STILL_ACTIVE` does not read as running |
| `a_process_ended_while_being_sampled_reads_as_ended` | both | five children killed while another thread reads them: every read is a measurement or `Exited`, never a failure or a reading after the end |
| `cpu_time_matches_a_controlled_workload` | both | an 800 ms single-thread spin reads 0.4 to 1.6 times that; idling adds under 100 ms (a wrong Mach timebase is about 40 times off) |
| `the_child_list_is_bounded` | macOS | the limit holds |
| `another_users_process_is_refused_or_read_never_misreported` / `a_protected_process_...` | each | refusal reported honestly |
| `handles_are_released_on_every_path` | Windows | handle count steady over 2,000 open and read cycles and 500 refused opens (pid 0, refused before any system call) |
| `reads_from_several_threads_and_cost` | each | four threads at once; cost per call printed |
| `errno_is_cleared_before_the_call_and_read_straight_after` | macOS (unit) | the `errno` contract |
| `other_platforms_report_unsupported` | Linux | `Unsupported`, nothing read |

## Evidence

| Run | Revision | Result |
|---|---|---|
| [49474824042](https://github.com/rowan-smith/Sorite/actions/runs/49474824042) | `5bf25f9` | macOS aarch64 6 of 6, Windows 7 of 7; checked independently by the owner (07:07Z) |
| [49504550793](https://github.com/rowan-smith/Sorite/actions/runs/49504550793) | `35b0f58` | Rust jobs passed: Windows 620 tests, macOS 628, none failed; the three new tests passed on both |
| Every later extended run on this branch (latest recorded green: [49634224948](https://github.com/rowan-smith/Sorite/actions/runs/49634224948) attempt 2, `7e0ae705`) | source unchanged | E-06 tests passed on macOS and Windows |

**Cleanup.** Windows: handle count steady over 2,000 open and read cycles (`handles_are_released_on_every_path`); every test child is killed and reaped by the test. macOS opens nothing that needs closing. Gap for the reviewer: no test makes `OpenProcess` itself fail and then counts handles; the failing path returns before a handle exists (`raw.is_null()`), which the reviewer should confirm by reading.

**Sampling costs** (GitHub-hosted virtual runners, debug builds; advisory, not gates):

| Platform | Cost per call (median / p95 / max) | CPU accuracy (800 ms spin) |
|---|---|---|
| macOS 15, Apple silicon | `read` 2.7 / 3.4 / 23.4 µs (run 49474824042); 3.2 / 4.5 / 83.1 µs (49504550793) | 799.2 ms (0.999); 786.3 ms (0.983) |
| Windows Server x64 | `open` + `read` 3.6 / 4.1 / 25.6 µs; 2.8 / 3.2 / 2,375.1 µs (one outlier of 1,000) | 750.0 ms (0.938); 671.9 ms (0.840; tick-based accounting on a shared VM) |

The monitor samples only while its view is open (or the user enabled continuous sampling), so these costs are paid per visible sample, per process.

## Not yet done

- **The independent soundness review itself.** The preliminary review (at `09d9d30`) and the owner's follow-up are recorded in the [register](./unsafe-exceptions.md#e-06-read-only-process-accounting-ide-sys); a reviewer who did not write the code must read every `unsafe` block at `35b0f586` and record the result in the [validation ledger](../roadmap/phase-3-validation.md#030-amendments).
- **Integration.** Once approved, the resource monitor uses E-06 for macOS and for Windows' own CPU and per-member memory, with the identity checks of invariant 3; that integration and its tests are separate work.
- **Physical hardware.** Windows, Apple silicon and Intel Mac figures come from CI virtual machines only.
