# E-06 final review package

**For the independent soundness review and the owner's final approval of [E-06](./unsafe-exceptions.md#e-06-read-only-process-accounting-ide-sys).** Status: **approved** on 2026-12-16 under [ADR 0064](../adr/0064-unsafe-rust-exception-policy.md), after the independent source review of the exact implementation recorded here (all 18 `unsafe` blocks, the private `unsafe fn`, the safe interface and the lint boundaries; no blocking memory-soundness issue). Integration into the resource monitor is approved subject to the conditions in the [register](./unsafe-exceptions.md#e-06-read-only-process-accounting-ide-sys) and validated separately. Prepared 2026-12-15 for the Phase 3 036 checkpoint; corrected on 2026-12-16 after the owner's review of the package (see [Corrections](#corrections-2026-12-16)).

## Exact source

The code under review is the revision that carries this version of the package (commit `phase3(e06): ...` of 2026-12-16, recorded in the [validation ledger](../roadmap/phase-3-validation.md#e06-corrections)). Blob hashes, as `git hash-object` gives them, so a reviewer can confirm they read the same bytes:

| File | Blob | Lines | `unsafe` |
|---|---|---|---|
| `crates/ide-sys/src/process_metrics/macos.rs` | `9554cdc586b0ba3ea9cae40158b7e4d182186cae` | 359 | 1 `unsafe fn` (`pidinfo_into`) and 12 blocks, none in its unit tests |
| `crates/ide-sys/src/process_metrics/windows.rs` | `4956a282742c9c64dcca6c3a2eb6810e681bef84` | 224 | 6 blocks |
| `crates/ide-sys/src/process_metrics/mod.rs` (safe interface) | `7403deb4ad101c1cf218ec66a5f246e9f698c0ac` | 187 | none |
| `crates/ide-sys/src/lib.rs` (lint gates) | `39a8e6bbcba3e72b24a1b15c0b1fd76c462d675d` | 15 | none |
| `crates/ide-sys/tests/process_metrics.rs` | `19f9309cca39ab5013bfcf1216f89b613e302c2c` | 588 | none |
| `crates/ide-sys/Cargo.toml` | `b6d67be31eff6a6f5d5f4659339fe5852667206c` | 41 | — |

History: `80f38985` (first implementation), `5bf25f9f` (preliminary review corrections), `35b0f586` (follow-up corrections), then the 2026-12-16 corrections. Review with `git diff 80f38985~1 HEAD -- crates/ide-sys` at that revision.

## Operation allowlist

Exactly the operations in `unsafe-exceptions.toml` (entry `E-06`); `tools/ci/unsafe_check.py` fails CI if any `unsafe` block in these modules calls anything else, or if `unsafe` appears in a module the register does not list.

| Platform | Operation | Used for | Arguments allowed |
|---|---|---|---|
| macOS | `proc_pidinfo` | process identity and task figures | `PROC_PIDTBSDINFO`, `PROC_PIDTASKINFO` only, into owned zeroed structs of exact size |
| macOS | `proc_pid_rusage` | physical footprint | `RUSAGE_INFO_V2` only |
| macOS | `proc_listchildpids` | children of a process | a mutably borrowed `c_int` buffer and at most its byte size (never a null buffer) |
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

1. **Memory.** Every buffer is an owned value, zeroed before the call and passed with its exact size. `proc_pidinfo` reports how many bytes it wrote, and anything other than the structure's size is refused before a field is read. `proc_pid_rusage`, `GetProcessTimes` and `K32GetProcessMemoryInfo` report only success; their structures are plain integers, valid whatever they contain, so a partly written structure is still a valid value. `proc_listchildpids` reports a pid count, and only that many slots (at most the buffer) are read. No generic zero-initialisation (concrete `bsd_info` and `task_info` wrappers over one private `unsafe fn` with a written contract).
2. **Handles.** A Windows handle is owned by `Process`, opened with the minimum rights, closed exactly once in `Drop` on every path; the current-process pseudo-handle is never closed. No pointer or handle leaves the crate.
3. **Identity.** macOS reads the start time (and pid) before and after the other figures and reports `Exited` if either changed (pid reuse). Windows reads through a handle, which pins the pid. **Mandatory at integration** (owner, 2026-12-16): after opening, the caller confirms the pid is still the process it expects. Windows: still a member of the job it expects. macOS: the same start time as when it was listed.
4. **Exit.** Windows: `WaitForSingleObject(handle, 0)` before and after the figures; `WAIT_OBJECT_0` is ended, `WAIT_TIMEOUT` running, `WAIT_FAILED` an error with its code, anything else a failure. Neither exit code nor exit time is used. macOS: `PROC_PIDTBSDINFO` is asked with `arg` 0, so the kernel does not look up zombies (xnu `proc_pidinfo` looks for them only when `arg` is set); a process that has ended, reaped or not, answers `ESRCH` and is `Exited`. A changed start time is a new process. A changed parent alone is not checked: it is reparenting, the same process.
5. **Child lists.** libproc returns 0 both for no children and for a failed call (it turns the kernel's `-1` into 0, leaving the reason in `errno`). `errno` is cleared just before `proc_listchildpids` and read just after (`list_children`); `child_count` decides: 0 pids with `errno` set is an error, 0 with `errno` 0 a genuine empty list. A parent that does not exist also gives 0 with `errno` 0 (the kernel filters its list by parent), so `children` reads the parent's identity before and after and an ended parent is an error, never an empty tree. A full buffer is reported as possibly cut. The list is bounded by the caller's limit.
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

`crates/ide-sys/tests/process_metrics.rs`, run on macOS and Windows wherever CI runs the full Rust suite on those platforms (the extended tier; other tiers only build them), and on Linux in every tier:

| Test | Platforms | Checks |
|---|---|---|
| `this_process_reads_with_macos_measures_only` / `..._windows_...` | each | only that platform's measures are present |
| `a_child_is_listed_read_and_reported_ended` / `a_child_is_read_through_its_handle_and_reported_ended` | each | a child is found, read, and reads as ended after it exits |
| `a_process_that_exited_with_code_259_reads_as_ended` | Windows | an exit code equal to `STILL_ACTIVE` does not read as running |
| `a_process_ended_while_being_sampled_reads_as_ended` | both | five children killed while another thread reads them: every read is a measurement or `Exited`, never a failure or a reading after the end |
| `cpu_time_matches_a_controlled_workload` | both | an 800 ms single-thread spin reads 0.4 to 1.6 times that; idling adds under 100 ms (a wrong Mach timebase is about 40 times off) |
| `the_child_list_is_bounded` | macOS | the limit holds |
| `an_ended_child_not_yet_reaped_reads_as_ended` | macOS | a zombie (pid still held, so not reused) reads `Exited`, and listing its children fails rather than answering empty |
| `another_users_process_is_refused_or_read_never_misreported` / `a_protected_process_...` | each | refusal reported honestly |
| `handles_are_released_on_every_path` | Windows | handle count steady over 2,000 open and read cycles and 500 opens of pid 0 (refused before any system call), in the shared test process |
| `handle_count_is_stable_in_an_isolated_process` | Windows | the test binary re-runs itself with only `handle_stability_helper`, so no other test opens handles meanwhile; after a warm-up, four rounds of 1,000 × (open and read a running child, `OpenProcess` of a pid that names no process, which really fails with `ERROR_INVALID_PARAMETER`, open and read a process that ended while its handle is held, open the System process): no round more than 16 handles above the baseline and no growth from the first round to the last (at most 4). A leak of one handle per call would add 1,000 per round. Counts printed |
| `reads_from_several_threads_and_cost` | each | four threads at once; cost per call printed |
| `errno_is_cleared_before_the_call_and_read_straight_after` | macOS (unit) | the `errno` contract |
| `a_failed_child_listing_is_an_error_and_an_empty_one_is_empty` | macOS (unit) | a listing the kernel really refuses (`ENOMEM`: a buffer smaller than one pid, xnu `proc_listpids`) is `Failed(ENOMEM)`, then a fresh childless child is `Ok(0)`, each with a stale `errno` left beforehand; every `child_count` case |
| `other_platforms_report_unsupported` | Linux | `Unsupported`, nothing read |

## Evidence

| Run | Revision | Result |
|---|---|---|
| [49474824042](https://github.com/rowan-smith/Sorite/actions/runs/49474824042) | `5bf25f9` | macOS aarch64 6 of 6, Windows 7 of 7; checked independently by the owner (07:07Z) |
| [49504550793](https://github.com/rowan-smith/Sorite/actions/runs/49504550793) | `35b0f58` | Rust jobs passed: Windows 620 tests, macOS 628, none failed; the three new tests passed on both |
| Every later extended run on this branch (latest recorded green: [49634224948](https://github.com/rowan-smith/Sorite/actions/runs/49634224948) attempt 2, `7e0ae705`) | source unchanged | E-06 tests passed on macOS and Windows |

**Cleanup.** Windows: handle counts measured in a process of their own over every path, including real `OpenProcess` failures (`handle_count_is_stable_in_an_isolated_process`; extended run 49700886506: baseline 95 handles, 95 after each of the four rounds of 4,000 calls; [ledger](../roadmap/phase-3-validation.md#e06-corrections)); every test child is killed and reaped by the test. A failed `OpenProcess` returns before a `Handle` exists (`raw.is_null()`), so nothing can leak there; the isolated test now also shows it. macOS opens nothing that needs closing.

**Sampling costs** (GitHub-hosted virtual runners, debug builds; advisory, not gates):

| Platform | Cost per call (median / p95 / max) | CPU accuracy (800 ms spin) |
|---|---|---|
| macOS 15, Apple silicon | `read` 2.7 / 3.4 / 23.4 µs (run 49474824042); 3.2 / 4.5 / 83.1 µs (49504550793) | 799.2 ms (0.999); 786.3 ms (0.983) |
| Windows Server x64 | `open` + `read` 3.6 / 4.1 / 25.6 µs; 2.8 / 3.2 / 2,375.1 µs (one outlier of 1,000) | 750.0 ms (0.938); 671.9 ms (0.840; tick-based accounting on a shared VM) |

The monitor samples only while its view is open (or the user enabled continuous sampling), so these costs are paid per visible sample, per process.

## Corrections (2026-12-16)

After the owner's review of this package:

| Discrepancy or weakness | Now |
|---|---|
| The allowlist described a null-buffer probe for `proc_listchildpids`; the code never made one | Removed from the package and the register; the call always gets a real buffer |
| Invariant 4 said a changed parent marks a new process; the code does not check it | Corrected: reparenting is the same process; exit is `ESRCH` (zombies included, `arg` 0) and reuse a changed start time |
| Invariant 1 said every call's reported size is checked | Stated per call: only `proc_pidinfo` reports a size, and it is checked |
| The Windows module's safety notes still listed an exit-code buffer | Removed (exit is decided by `WaitForSingleObject` only) |
| The macOS unit test said it checked a failed listing, but only asserted `count >= 0` for launchd | `a_failed_child_listing_is_an_error_and_an_empty_one_is_empty` causes a real kernel refusal and a real empty list; the decision is a separate function, tested case by case |
| Windows handle evidence came from the shared test process, and the refused opens never reached `OpenProcess` | `handle_count_is_stable_in_an_isolated_process` (above) |
| Unsafe block counts included one in a unit test | The unit tests now use the safe wrappers; 12 blocks, all in the module's code |
| Tests were said to run in every CI tier | They run in the extended tier on macOS and Windows |

## Not yet done

- **The independent soundness review itself.** A reviewer who did not write the code must read every `unsafe` block at the revision above and record the result in the [validation ledger](../roadmap/phase-3-validation.md#030-amendments). The earlier reviews are recorded in the [register](./unsafe-exceptions.md#e-06-read-only-process-accounting-ide-sys).
- **Integration** (needs explicit approval first). The resource monitor would use E-06 for macOS and for Windows' own CPU and per-member memory. The identity and job-membership checks of invariant 3 are mandatory parts of that integration and its tests.
- **Physical hardware.** Windows, Apple silicon and Intel Mac figures come from CI virtual machines only.
