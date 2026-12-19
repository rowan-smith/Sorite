# Unsafe exception register

**Status: in force under [ADR 0064](../adr/0064-unsafe-rust-exception-policy.md), accepted by the owner on 2026-12-11 with amendments.** This page is the record. `unsafe-exceptions.toml` at the repository root mirrors it for CI, where `tools/ci/unsafe_check.py` enforces it on every push next to the compiler lints (UP-002). Change both together.

This is the list of every place where first-party Rust may use `unsafe`. **An approval covers the named modules and operations only, never the crate around them.** Anything not listed here as Approved must not contain `unsafe` in shipped code.

:::warning[Never in these areas]

No exception can be granted in the application, `ide-core`, language services, the editor and text model, the UI, extensions, AI, version control or general business logic. Those crates keep `unsafe_code = "forbid"` and use exceptions only through their safe APIs.

:::

## Entries

| Id | Exception | Module | Platforms | Category | Status |
|---|---|---|---|---|---|
| E-01 | Owner-only access list for the run secrets file | none (was `crates/ide-private-file`, deleted) | Windows | Security | **Retired** 2026-12-15 (036) |
| E-02 | Suspended start before job assignment | `crates/ide-sys-job/src/windows.rs` (implemented, reviewed 2026-12-19, awaiting owner approval) | Windows | Correctness | **Approved in principle** 2026-12-11 |
| E-03 | Handle-based save publication | `crates/ide-sys/src/windows/fs.rs` (proposed) | Windows | Correctness (data integrity) | Candidate, conditional, **unapproved** |
| E-04 | Session ownership through `pre_exec` + `setsid` | none | Unix | Correctness | Candidate, **unapproved** |
| E-05 | glibc `mallopt` / `malloc_trim` | none | Linux (glibc) | Performance | Candidate, **unapproved** |
| E-06 | Read-only process accounting | `crates/ide-sys/src/process_metrics/macos.rs`, `crates/ide-sys/src/process_metrics/windows.rs` | macOS, Windows | Correctness (resource monitor) | **Approved** 2026-12-16 (in principle 2026-12-15) |

The reasoning for each is in the [limitations review](../roadmap/unsafe-exception-review.md). Statuses are defined in ADR 0064 section 9.

### E-01: owner-only access list (`ide-private-file`)

**Retired 2026-12-15 (Phase 3 036).** Secrets now live in the operating system's credential store ([ADR 0091](../adr/0091-credential-store.md)): Windows Credential Manager through `ide-credentials`, which has no `unsafe` (the platform calls are in the reviewed `keyring` store crates). Without Credential Manager, Windows refuses to save a secret, with the reason; there is no file fallback on Windows. `crates/ide-private-file` is deleted; its Unix helpers (`O_NOFOLLOW` open, `fchmod`, `0600` create) moved into the core's file module without `unsafe`, for the visible Unix-only fallback file. The record below is kept as history.

- **Why.** On Windows a file inherits its folder's access list, which outside the profile often lets every user read it. The run secrets file (ADR 0063) needs a protected list with one entry for the current user, and checking it needs the same calls. No safe API exists in `std` or the tree.
- **Approved operations:** `GetCurrentProcess`, `OpenProcessToken`, `CloseHandle`, `GetTokenInformation(TokenUser)`, `IsValidSid`, `SetEntriesInAclW`, `SetSecurityInfo`, `GetSecurityInfo`, `GetSecurityDescriptorControl`, `GetAclInformation`, `GetAce`, `EqualSid`, `LocalFree`, and reads of `TOKEN_USER`, the ACE header and `ACCESS_ALLOWED_ACE` fields through pointers those calls returned. Since UP-003 (2026-12-11) the access list is set and read **through the open file** (`SetSecurityInfo`/`GetSecurityInfo` on a handle opened with `WRITE_DAC`/`READ_CONTROL`); the path-based `SetNamedSecurityInfoW`/`GetNamedSecurityInfoW` are removed and no longer approved.
- **Safe interface.** `create_new(&Path) -> File` (a new file, private before anything is written; on Windows it shares only deletion, so no other process can open it while it is written), `open_existing(&Path) -> File` (no links or reparse points), `restrict(&File)` (sets the list, then verifies it through the same handle and fails if it does not read back as owner-only), `is_owner_only(&File)`. Unix uses safe `0600` through `fchmod`.
- **Invariants.** Token handle closed exactly once (`Token` guard); `TOKEN_USER` buffer aligned for its type and outliving the SID pointer into it; `LocalFree` exactly once for system-allocated lists and descriptors (`Local` guard); an ACE's SID cannot outlive the list it points into (borrowed `Entry`); the ACE is read only after its header says `ACCESS_ALLOWED_ACE`. Each block holds one unsafe operation. No global state; safe from several threads (tested). Documented in the module's `# Safety` section.
- **Tests.** `crates/ide-private-file/tests/owner_only.rs` on Windows CI: one full-access entry, every `icacls` widening detected and repaired, inherited folder access not leaking, reduced owner access not reported private, a handle without `WRITE_DAC` refused, a change that cannot be read back reported as an error, no other handle can read a new file while it is written, reparse points refused, no handles left after 1,000 calls, missing path, many files, threads. Unix: links and FIFOs refused, the open file changed even after its path moves.
- **Residual risks (recorded, not closed).** Windows sharing keeps others from reading or writing the new file while it is written, but not from opening it only for the right to change its access list: a user to whom the folder's inherited access already grants full control could, in the moment between creation and `restrict`, open such a handle and keep it. Closing that needs the file created with its access list in place (`CreateFileW` with security attributes), a new operation that would need approval. A file owned by another user is not checked for its owner. Both are reviewed when 036 retires the entry.
- **Closed gaps (UP-003):** Windows Clippy with the policy lints in CI; blocks split to one operation each; the list set and checked by handle; the module `# Safety` section.
- **Fallback.** None weaker: if the access list cannot be set or verified, no secret is written (as today).
- **Exit.** Retire when Phase 3 036 stores Windows secrets in Credential Manager and removes the Windows secrets file. If the credential store is unavailable on Windows, secrets are refused with a visible error; Sorite never falls back silently to weaker storage.
- **Approved by** the owner, 2026-12-11 (ADR 0063, Phase 3 018), confirmed with the handle-based rework in ADR 0064's owner decision. **Re-review:** next phase checkpoint, and when 036 lands.

### E-02: suspended start before job assignment

- **Why.** A supervised child can start a grandchild before it is assigned to its kill-on-close job; that grandchild escapes and outlives the IDE. npm `.cmd` language-server shims hit this window by design.
- **Shape.** `std::process::Command` with `CREATE_SUSPENDED` added to the caller's flags (safe), job assignment with `win32job` (safe), then resume the single primary thread.
- **Operations that may be approved:** `CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD)`, `Thread32First`, `Thread32Next`, `OpenThread(THREAD_SUSPEND_RESUME)`, `ResumeThread`, `CloseHandle`. Anything else needs a new approval.
- **Safe interface.** As implemented (AG-012, 2026-12-19): `ide_sys_job::spawn_suspended(&mut Command, flags, assign: &mut dyn FnMut(&Child) -> io::Result<()>) -> io::Result<Child>`. The job is created and assigned by `ide-process` with `win32job` (safe) inside `assign`, so the unsafe crate needs no job type; no raw handles in the signature. It is a crate of its own (`ide-sys-job`) rather than a module of `ide-sys`, so that the approved E-06 code in `ide-sys` stays usable while nothing may depend on E-02 code (`unsafe_check.py`).
- **Until approved.** No crate depends on `ide-sys-job`; tests install it as a dev-dependency through `ide_process::set_suspended_spawner`, a hook that exists only with the test feature `test-hooks` (never in a product build, `tools/ci/release_features.py`), so Windows CI runs every supervised spawn of those test processes through it. Without it, Windows refuses agent-held starts (no downgrade) and the person's processes keep the spawn-then-assign path. Once approved, `ide-process` calls it directly and the hook goes.
- **What it guarantees.** The child, and anything it starts, runs inside the job, against the child itself and against processes that do not interfere. A same-user process that resumes the child first is detected (the start fails and says containment may have been bypassed) but a grandchild started in that instant escapes; a same-user process that terminates the suspended thread can make its id resume an unrelated thread once. Both are recorded residuals in ADR 0102 section 4.
- **Validation (UP-004), in `crates/ide-sys-job/src/windows.rs` tests:** one suspended thread and nothing executed before assignment (a marker the child would write); nested jobs hold the child and the grandchild of a `.cmd` shim; breakaway refused; caller's creation flags reach the child (console window probe); a child resumed early is stopped as a possible bypass; suspend counts other than 1 and a second thread are refused (unit-tested: raising a count needs `SuspendThread` and adding a thread needs `CreateRemoteThread`, neither registered); a failed or panicking assignment kills the child; a parent dying during creation leaves a child that ran nothing. Independent soundness review: 2026-12-19, no P0, findings addressed (`/mnt/project-files/reviews/e-02-soundness-review.md`).
- **Conditions before it becomes Approved** (UP-004): implementation, the validation list in UP-004 (thread identity, creation-flag preservation, suspension counts, nested jobs, failure cleanup, parent dying during creation), and an independent soundness review.
- **Fallback.** Today's spawn-then-assign path, kept compiled and tested (`ide-process` test binaries that never install the spawner, such as `console.rs`).
- **Known gap kept open.** Terminals spawned by `portable-pty` keep the race; tracked as an explicit follow-up.
- **Exit.** Retire if `std` gains a safe way to start a child inside a job.

### E-03: handle-based save publication (conditional, unapproved)

- **Why.** On Windows another program saving by rename can slip in between Sorite's content check and its rename and lose a change; Linux and macOS already prevent this with an exchange.
- **Shape.** After the safe parent pinning of UP-005, rename the verified target by handle to a backup name in the pinned folder, publish without replacing, remove the backup after an identity check, restore it by handle on conflict. This preserves data; it is **not** atomic publication (the name is briefly absent). NTFS and ReFS only.
- **Condition.** Proposed for approval only if UP-005 demonstrates that the safe mitigations leave the race open, and only with the requirements in UP-006 (crash recovery, interruption between steps, metadata preservation, concurrent writers, backup recovery).

### E-04 and E-05 (unapproved)

Kept as Candidate so the decision and its evidence stay visible. E-04: safe alternatives are preferred (UP-007); reconsidered only if they prove unworkable and `std` has not stabilised `process_setsid`. E-05: reconsidered only through the Phase 4H allocator evaluation (P4H-006, amended by UP-008) with reproducible evidence that `mallopt` or `malloc_trim` clearly beats launcher tunables and a replacement allocator.

### E-06: read-only process accounting (`ide-sys`)

- **Why.** The resource monitor (ADR 0087) needs each process's CPU time and memory. Linux reads `/proc` safely. macOS and Windows have no safe API for another process's figures: `std` has none, `win32job` (already used) covers job totals and our own handles only, `sysinfo` is a large dependency that reports only resident or working-set memory (and Windows private commit as "virtual memory"), and `libproc` needs `bindgen` and `libclang` in every macOS build and still leaves CPU units unconverted. The comparison is in [ADR 0087](../adr/0087-resource-monitor.md#cross-platform-figures).
- **Approved operations** (and nothing else): macOS `proc_listchildpids`, `proc_pidinfo` with `PROC_PIDTBSDINFO` and `PROC_PIDTASKINFO`, `proc_pid_rusage` with `RUSAGE_INFO_V2`, `mach_timebase_info`, and `__error` only to clear and read the calling thread's `errno` around `proc_listchildpids`; Windows `OpenProcess` with `PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE` only, `GetCurrentProcess`, `GetProcessTimes`, `K32GetProcessMemoryInfo`, `WaitForSingleObject` with a zero timeout only (to see whether the process has ended), `CloseHandle`. Read-only: no process is changed, signalled, blocked on, terminated or has its memory read. The `__error`, `SYNCHRONIZE` and `WaitForSingleObject` additions were approved by the owner on 2026-12-15 (09:02Z); `GetExitCodeProcess` was removed with them.
- **Safe interface.** `ide_sys::process_metrics`: `read(pid)` and `children(pid, limit)` (macOS), `Process::open(pid)`, `Process::current()` and `Process::read()` (Windows). They return `ProcessUsage` with `Memory { resident_kib, phys_footprint_kib, working_set_kib, private_commit_kib }`, each named for its platform's meaning, or `Unavailable { Exited, AccessDenied, Unsupported, Failed }`. No pointer or handle crosses the crate boundary.
- **Invariants.** Every buffer is an owned, zeroed value passed with its exact size; where the call reports how much it wrote (`proc_pidinfo`) that size must equal the structure's, and the other calls fill structures of plain integers that are valid whatever they contain. The Windows handle is owned by `Process`, closed once in `Drop`, and has the minimum right; the current process's pseudo-handle is never closed. Identity: macOS reads the start time before and after the other figures and reports `Exited` if it or the pid changed, and an ended but unreaped process answers `ESRCH`; Windows reads through a handle (which pins the pid). **Mandatory at integration** (owner, 2026-12-16): the caller confirms after opening that the pid is still the process it expects (Windows: still a member of the job it expects; macOS: the same start time as when it was listed). Documented in each module's `# Safety` section.
- **Reuse.** Job-object accounting (`win32job`, safe) stays the source of each supervised tree's CPU and membership on Windows; E-06 adds only what jobs do not give: Sorite's own CPU time and the memory of each process in Sorite's own jobs.
- **Tests.** `crates/ide-sys/tests/process_metrics.rs` on macOS and Windows CI: own process with only that platform's measures, a child listed and read, an ended child reported `Exited` through a held handle, a reused pid seen as a new process, refused processes (launchd, System) reported honestly, the child list bounded, 2,000 open and read cycles leaving no handles, handle-count stability measured in an isolated process over every path (16,000 calls), an ended but unreaped child read as ended, a refused child listing told apart from a genuine empty one, four threads at once, and the cost per call (advisory).
- **Preliminary review** (independent source review at `09d9d30`, 2026-12-15: architecture acceptable, six corrections):

  | Finding | Correction |
  |---|---|
  | 1. Generic `pidinfo<T: Copy>` could zero-initialise an unsuitable type | Replaced by concrete `bsd_info` and `task_info` wrappers over one private `unsafe fn` with a written contract; no generic zero-initialisation remains |
  | 2. A process may exit with code 259 (`STILL_ACTIVE`) | The exit time from `GetProcessTimes` also decides: non-zero means ended. Test `a_process_that_exited_with_code_259_reads_as_ended` |
  | 3. CPU conversion untested against a known workload | `cpu_time_matches_a_controlled_workload`: a child spins one thread for 800 ms; the CPU read must be 0.4 to 1.6 times that (a wrong Mach timebase is about 40 times off), and idling must add under 100 ms. The ratio is printed per platform and architecture |
  | 4. `proc_listchildpids` units and errors | libproc returns a pid count, and 0 for a refused call as for "no children". `children` checks the parent is the same process before and after, and treats a full buffer as possibly cut. An ended parent is an error, never an empty tree (test) |
  | 5. Identity and attribution at integration | Integration requirement: Windows confirms job membership after opening each handle; macOS treats an exit or a changed start time as a new or ended process (a changed parent alone is reparenting, the same process), and an unreadable child list as incomplete |
  | 6. Platform evidence | Windows and macOS CI results, handle-cleanup counts and per-call cost recorded in the [validation ledger](../roadmap/phase-3-validation.md#030-amendments); the full soundness review is still to come |

- **Follow-up review** (owner, after extended run 49474824042, 2026-12-15):

  | Finding | Correction |
  |---|---|
  | Windows: the exit time is undefined for a running process | Exit is decided only by `WaitForSingleObject(handle, 0)`: `WAIT_OBJECT_0` ended, `WAIT_TIMEOUT` running, `WAIT_FAILED` an error with its code, anything else a failure. Checked before and after the figures, so a process that ends while read is reported ended. Neither the exit code nor the exit time is used |
  | macOS: a failed second call could read as an empty list | `errno` is cleared just before `proc_listchildpids` and read just after; 0 pids with `errno` set is an error; 0 pids with `errno` 0 is a genuine empty list; a full buffer is reported as possibly cut. The parent identity checks stay |

  Tests: `a_process_that_exited_with_code_259_reads_as_ended` (Windows), `a_process_ended_while_being_sampled_reads_as_ended` (both: five children killed while another thread reads them; every read is a measurement or "ended", never a failure or a reading after the end), `errno_is_cleared_before_the_call_and_read_straight_after` (macOS unit test), and the empty-list and ended-parent checks.

- **Corrections before final approval** (owner, 2026-12-16): the package and this entry are reconciled with the code (the null-buffer probe and the "changed parent" check were described but never implemented, and are no longer claimed; the returned-size claim is stated per call; the Windows module no longer mentions an exit code). macOS child listing is split into `list_children` (the call, with `errno` around it) and `child_count` (the decision); `a_failed_child_listing_is_an_error_and_an_empty_one_is_empty` makes the kernel really refuse a listing (`ENOMEM`, a buffer smaller than one pid) and reads a genuine empty list right after, and `an_ended_child_not_yet_reaped_reads_as_ended` covers a zombie. Windows `handle_count_is_stable_in_an_isolated_process` measures handle counts in a process of its own over every path, including real `OpenProcess` failures. No operation was added and no product crate uses the entry.
- **Final review package:** [E-06 final review package](./e06-review-package.md) (exact revisions, allowlist, invariants, tests, failure handling, cleanup, costs).
- **Independent review and final approval** (owner, 2026-12-16): the independent source review of the exact implementation in the [final review package](./e06-review-package.md) inspected all 18 `unsafe` blocks, the private `unsafe fn`, the safe public interface and the lint boundaries, and found no blocking memory-soundness issue. The corrected platform tests and the isolated Windows handle evidence (95 handles before and after 16,000 calls) were accepted. E-06 is **approved** under ADR 0064, restricted to the modules and operation allowlist above: no wider exception, no `unsafe` elsewhere, no further process access rights.
- **Integration conditions** (resource monitor, approved subject to these): Windows job membership revalidated after opening each handle; macOS identity and start time validated across listing and sampling; no unrelated process counted; bounded sampling, none while hidden unless the person turned it on; platform-specific metric names and incomplete results reported; no double counting of job CPU totals and per-process figures; no raw handle or pointer across the safe API; integration regression tests on every applicable platform. Wrapper approval and integration validation are recorded separately in the validation ledger: [wrapper](../roadmap/phase-3-validation.md#e06-final-approval), [integration](../roadmap/phase-3-validation.md#e06-integration). Integrated in `ide-core` resource monitor on 2026-12-16. Physical-hardware performance evidence remains outstanding.
- **Status.** Approved on 2026-12-16 (in principle 2026-12-15).
- **Fallback.** Without it, macOS figures are unavailable and Windows rows show job totals and supervised roots' memory only (today's behaviour).
- **Exit.** Retire if `std` or a small maintained safe crate provides these readings.

## Adding or changing an entry

1. Write the case under ADR 0064 section 2: benefit, evidence, and why each safer alternative falls short.
2. Add the entry here and in `unsafe-exceptions.toml` as Candidate, naming modules and operations.
3. Get the owner's explicit approval; record the date and where it was given. Only then may code land (Approved in principle: on a branch, not shipped, until the soundness review passes).
4. The change carries the module's `# Safety` documentation, the tests of ADR 0064 section 7 and, for performance, the benchmark of section 8.
5. An independent review (someone who did not write it) reads every `unsafe` block before merge.

Adding an operation or a platform to an approved entry is a change that needs the same approval. Retiring an entry removes the code and marks it Retired with the date, in the same commit.

## How owner review is enforced

Checked on 2026-12-11 through the GitHub API (`rowan-smith/Sorite`, public, user-owned):

| Setting | State |
|---|---|
| Ruleset "Main" on the default branch | Active: no deletion, no force push, changes by pull request only (one approval, code-owner review, stale approvals dismissed, squash merge) |
| Bypass | The owner may bypass the ruleset always |
| Required status checks | **None** in the ruleset (the owner action below adds `CI result`) |
| `CODEOWNERS` file | Added with UP-002 (`.github/CODEOWNERS`): workflows, CI tooling, lint tables, toolchain, `deny.toml`, this register and its mirror, ADR 0064 and the exception crates |
| Integration branches (`claude/project-thread-*`) | No protection or ruleset |

**Limitations to know:**

- In a single-maintainer repository the owner cannot approve their own pull request, so the approval rule is met in practice through the owner's bypass. A required approval does not add a second reviewer.
- Claude sessions push with the owner's GitHub access. GitHub cannot tell a session apart from the owner, so any control the owner can satisfy (labels, approvals, bypass) a session could technically satisfy too. The real control is that **only the owner merges to the default branch**, which sessions never do, plus required checks that nobody can satisfy without passing them.
- Integration branches carry work before it reaches the default branch, without review. The policy is enforced there by CI (lints and the boundary check), and by the owner at merge.

**What is enforced, and what is procedure.**

| | How |
|---|---|
| Changes reach `main` only by pull request; no force push or deletion | **Technically enforced** (ruleset "Main") |
| Lints on every platform, boundary check and tests pass | **Technically enforced** once the `CI result` check is required (UP-002); `CI result` fails if a required job was skipped |
| Owner approval of an exception | **Procedural**: recorded in this register with date and source |
| Independent soundness review | **Procedural**: recorded in the validation ledger; GitHub does not enforce it |
| Identity separation between the owner and Claude sessions | **Not provided**: sessions use the owner's credentials |

The owner has acknowledged the bypass and single-maintainer limits (2026-12-11); no extra repository administration is added to work around them.

### What `CI result` checks

`CI result` is the one check to require. The plan job publishes every job and platform leg it selected; `CI result` fails when any of them was skipped, cancelled or never ran, and when any job failed. Jobs the plan did not select are listed as not applicable. The selected jobs always include the **Unsafe boundary check** (register, lint tables, sources, patches, configuration, and the seeded lint cases), and every Rust change selects Clippy on Linux, Windows and macOS, whatever the tier.

### Owner action: require the check

Repository settings are the owner's to change; sessions only verify them read-only afterwards and record the result here. The check name `CI result` already reports on every push. Steps, to confirm against the live settings:

1. Settings → Rules → Rulesets → **Main** (target: default branch).
2. Enable **Require status checks to pass**; add the check **`CI result`** with source **GitHub Actions**. Leave "Require branches to be up to date before merging" off (it adds rebases without adding safety here).
3. Keep the existing rules (pull request with code-owner review, block force pushes, restrict deletions) and the existing bypass entry, which the owner has acknowledged.
4. Leave "Do not require status checks on creation" off.
