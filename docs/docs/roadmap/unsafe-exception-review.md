# Unsafe limitations review (December 2026)

**Status: reviewed by the owner on 2026-12-11 with [ADR 0064](../adr/0064-unsafe-rust-exception-policy.md) (accepted in principle, with amendments). Decisions are in the summary; nothing here is implemented yet.** Written from `claude/project-thread-yyz7ay` at `6f35b83` (Phase 3 018) on the pinned toolchain, Rust 1.97.0.

This page revisits the six places where the ban on `unsafe` left a documented limitation, and recommends whether each deserves an exception under ADR 0064. The outcome feeds the [exception register](../development/unsafe-exceptions.md) and tickets UP-001 to UP-008 in `/next-impl/unsafe-policy/`.

## Summary

| # | Limitation | Recommendation | Owner decision 2026-12-11 |
|---|---|---|---|
| 1 | Windows process creation and job assignment race | Exception justified, small: suspended start, then resume | **E-02 approved in principle**, subject to implementation and independent soundness review (UP-004) |
| 2 | Windows saves are path-based (lost update, no identity check) | Safe mitigations first, then a conditional exception for handle-based rename | **E-03 conditional, unapproved** until UP-005 shows the need |
| 3 | Windows workspace reads: directory-swap race | No exception; safe parent pinning may close it, to be demonstrated | **UP-005**, alongside Phase 3 hardening; fail closed; nothing claimed until shown |
| 4 | Unix session ownership (`setsid`) | No exception; safe helper or wait for `std` | **E-04 unapproved**; UP-007 investigative |
| 5 | Linux allocator tuning (`mallopt`, `malloc_trim`) | No exception now; safe routes first, in P4H-006 | **E-05 unapproved**; Phase 4H evaluation with reproducible evidence (UP-008) |
| 6 | `ide-private-file` (Windows access lists) | Keep, temporary; fix the gaps | **E-01 kept**; handle-based operations approved; retire at 036 with no silent weaker fallback (UP-003) |

Facts checked for this review on the pinned toolchain (by compiling probes for `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-gnu`):

- `std::os::unix::process::CommandExt::setsid` is unstable (`process_setsid`, tracking issue 105376).
- `std::os::windows::process::CommandExt::raw_attribute` (needed for `PROC_THREAD_ATTRIBUTE_JOB_LIST`) is not available on stable.
- `MetadataExt::file_index` and `volume_serial_number` are unstable (`windows_by_handle`).
- `OpenOptionsExt::share_mode` and `custom_flags` are stable.
- `std::fs::rename` uses `FileRenameInfoEx` (POSIX semantics) on Windows 10 1607 and later where the filesystem supports it, per the `std` documentation.
- `winapi-util` (already in `Cargo.lock` through `same-file`, `walkdir` and `ignore`) exposes file index and volume serial safely.
- The `windows` crate stays in the tree through `accesskit_windows` and `fontique` whatever `ide-process` does; removing `win32job` would remove only `win32job` itself.

## 1. Windows process creation and job assignment

**Today.** `ide-process` (`src/platform.rs`) spawns with `std::process::Command` and `CREATE_NO_WINDOW`, then assigns the running child to a kill-on-close job through `win32job`. Terminals do the same in `session.rs` after `portable-pty` spawns the shell. A child that starts a grandchild before the assignment leaves that grandchild outside the job. Documented in [process supervision](../architecture/process-supervision.md) and ADR 0012.

**Why it matters.** The window is short but real, and the common case hits it: npm `.cmd` shims (`pyright-langserver`, `typescript-language-server`) are `cmd.exe` starting `node` straight away. An escaped server keeps running after the IDE closes it, holds file locks and uses memory. This is the correctness guarantee process supervision exists for.

**Safe alternatives.**

| Option | Result |
|---|---|
| `PROC_THREAD_ATTRIBUTE_JOB_LIST` through `std` | `raw_attribute` is unstable, and is itself an `unsafe fn` |
| Safe helper process: a tiny first-party launcher, assigned to the job, starts the real program after a "go" line on stdin | Works without `unsafe` in Sorite (children of a job member join the job). Costs an extra process per supervised child for its whole life, a second hop for stdio and exit codes, and diagnostics show the helper's pid. Its own start still races, though only our own code is in the window |
| Own `CreateProcessW` | Large `unsafe` surface (command-line quoting, environment block, inherited handles, pipes). Rejected |
| Accept the limit | The current state |

**Proposed exception (E-02).** Keep `std::process::Command` for everything it already does. Add `CREATE_SUSPENDED` to the creation flags (safe), assign the job with `win32job` (safe), then resume the single primary thread. Resuming is the only part that needs `unsafe`: `std` does not expose the thread handle, so the module finds the thread with a Toolhelp snapshot (`CreateToolhelp32Snapshot`, `Thread32First`/`Next` filtered by the child's pid), `OpenThread(THREAD_SUSPEND_RESUME)`, `ResumeThread`, `CloseHandle`. A suspended new process has exactly one thread, and the process handle held by `Child` keeps the pid from being reused, so the match is unambiguous. If assignment or resume fails, the child is killed while still suspended: nothing it would have run has run.

- About six FFI calls in one module of `ide-sys`, Windows only. Public API: `spawn_in_job(&mut Command) -> io::Result<(Child, Job)>`.
- Dependencies: none new (`windows-sys` 0.61 is in the tree). `win32job` stays; replacing it with own calls would remove one small crate but add more `unsafe`, so it is not recommended.
- Costs: one thread snapshot per spawn. Measure on a loaded machine (advisory); spawns are not on the typing path.
- Not covered: the terminal (`portable-pty` creates the process itself). The race stays for anything the shell's startup scripts launch; record it as a follow-up to raise with `portable-pty` upstream (a creation-flags hook would let the same suspended start apply).
- The owner's conditions (UP-004) add validation of: thread identity (exactly one thread, owned by the child), preservation of the caller's creation flags (`CREATE_NO_WINDOW` and any others), suspension counts (`ResumeThread` returns 1, so the thread was suspended exactly once and now runs), nested job objects (Sorite itself running inside a job, such as under Windows Terminal or CI), cleanup on every failure, and the parent dying during creation (the suspended child must not survive as a stray process; a kill-on-close job is only created after spawn, so this window needs its own test and, if it is real, a documented mitigation).
- Confirm that the job does not set `JOB_OBJECT_LIMIT_BREAKAWAY_OK`, so children cannot leave it with `CREATE_BREAKAWAY_FROM_JOB`; the doc line about "breaking away" then shrinks to processes that use silent breakaway settings we never set.

**Recommendation: justified.** Correctness and resource-cleanup benefit, no safe route without a permanent extra process, small and well-understood surface.

## 2. Windows handle-relative save publication

**Today.** `ide-core` `fsio.rs` (`mod publish`, `#[cfg(not(unix))]`) re-checks the parent folder by path and re-reads the target's content, then renames by path. On Linux and macOS the parent is pinned by an open handle and the publish is an atomic exchange, verified afterwards ([ADR 0010](../adr/0010-safe-document-persistence.md)). On Windows a writer racing the final rename can lose its change, a parent swapped for a junction between check and rename is not detected, and file identity is not compared.

**Safe mitigations available now (no exception).**

- **Pin the parent folder.** Open it with `custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)` and `share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)`, without `FILE_SHARE_DELETE`, and check through the handle that it is a directory and not a reparse point. While it is open, the folder should not be renamable or removable, so path operations under it should not be redirected; whether an in-place change to a reparse point is also prevented is an open question for UP-005 (see section 3). Same for its ancestors up to a point the user controls. None of this is claimed until UP-005 demonstrates it.
- **Compare identity** with `winapi-util::file::information` (file index and volume serial), already in the tree.
- **Hold off in-place writers** during the check: open the target with `share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)` while verifying its content, so no program can open it for writing in the window, and treat a sharing violation as "busy, try again". `std::fs::rename` can still replace it because the share mode allows delete and `std` uses POSIX rename semantics on supported systems.

**What safe Rust still cannot close.** Another program that saves by renaming its own temporary file over ours (most editors do) needs only delete access, which our share mode must allow for our own rename to work. So a rename-over racer can still slip in between our check and our rename.

**Proposed exception (E-03, conditional).** Handle-based rename, which makes Windows match the Unix protocol: open the target with delete access and no delete or write sharing, verify its content through that handle, rename it by handle to a backup name inside the pinned folder (`SetFileInformationByHandle` with `FileRenameInfoEx`), publish the temporary file to the target name without replacing, and remove the backup only after an identity check; on any conflict, put the backup back by handle. Readers see the name missing for an instant, which Linux exchange avoids. This is **data preservation, not atomic publication**: every version stays recoverable, but the switch is not a single atomic step. The owner's conditions (UP-006) add crash recovery (a backup left by a crash is found and offered on the next start), interruption between any two steps, metadata preservation (attributes, timestamps and, as today, documented limits on ACLs and alternate streams), protection against concurrent writers, and recovery of retained backup files.

- A handful of calls (`SetFileInformationByHandle`, a `FILE_RENAME_INFO` buffer with a variable-length name) in `ide-sys`, Windows only. Public API takes `&File` and `&OsStr`.
- Needs NTFS or ReFS; FAT, exFAT and SMB shares keep the current path-based protocol (fail closed to today's behaviour, never worse).
- Tests mirror the Unix stage-hook tests of ADR 0010 hardening 002.

**Recommendation: do the safe mitigations first (UP-005), then approve E-03 if the spike confirms the rename-over race remains**, which the analysis above expects. Benefit: user data integrity on the most common desktop platform.

## 3. Workspace-anchored reads and directory swaps

**Today.** `ide-core` `workspace_fs.rs` opens every component relative to its parent on Unix. On Windows each component is checked for links and junctions before the open and after the read; a swap undone between the two checks is not detected ([security](../architecture/security.md#workspace-anchored-reads)). Shared content (AI context, agent tools, Find in Files) could then come from outside the workspace.

**Safe candidate: pin the path while reading.** Walk from the workspace root, opening each folder with the flags and share mode from section 2 (no `FILE_SHARE_DELETE`, `FILE_FLAG_OPEN_REPARSE_POINT`), checking each handle is a real directory. While the chain of handles is open, the folders in it should not be renamable or removable. **Not yet shown:** whether a held handle also prevents an *in-place* change, where another program turns an existing folder into a junction or mount point (`FSCTL_SET_REPARSE_POINT`) without renaming it. Windows only allows that on an empty folder, and every folder in the chain except possibly the last contains the next pinned entry, but that reasoning must be demonstrated, including for the last folder and with and without `FILE_SHARE_WRITE` in the share mode. Until UP-005 demonstrates it on real Windows, the race is not described as closed, and security-sensitive reads (content shared with AI, agents or extensions) fail closed whenever pinning or the handle checks cannot be completed. The final file is opened with `FILE_FLAG_OPEN_REPARSE_POINT` and checked through its handle, as today. Traversal keeps the handle stack it already walks, so the cost is about one extra open per folder, not per file.

Other open questions for the spike: behaviour on SMB shares (share modes are enforced by the server), Dev Drive and ReFS; whether antivirus filters change sharing; how other programs react to a folder they cannot rename while Sorite reads it (the window is one read, bounded by the read limit). A program that already holds a folder open with delete access makes our open fail: that is fail closed, with a retry.

**Native alternative (not recommended now).** `NtCreateFile` with a `RootDirectory` handle, as `std` itself uses internally for `remove_dir_all`. It needs `OBJECT_ATTRIBUTES` and `UNICODE_STRING` set-up and NT status mapping: more `unsafe` than section 2, for a guarantee the safe pinning should already give.

**Recommendation: no exception.** Implement and test safe pinning (UP-005). Only if the spike shows a hole that pinning cannot close does `NtCreateFile` become a candidate, as an extension of E-03's module under a new owner decision.

## 4. Unix process session ownership

**Today.** Supervised processes get a new process group (`Command::process_group(0)`, stable). Terminals get a new session from `portable-pty`, and on Linux the whole session is swept through `/proc` and pidfds (`session.rs`). Tasks are group-owned, not session-owned, because `setsid` needs `pre_exec` (an `unsafe` function) or the unstable `process_setsid`.

**What a session would add.** On Linux the session sweep would also remove descendants that move to another process group (job-control shells, some build tools). Tasks would also lose access to the controlling terminal Sorite was started from, if any, so they cannot read from it or be stopped by it. Neither affects the desktop launch path, which has no controlling terminal. On macOS and the BSDs there is no session enumeration, so the gain is smaller still.

**Options.**

| Option | Notes |
|---|---|
| `pre_exec` with `rustix::process::setsid` | Small `unsafe`, `setsid` is async-signal-safe. But `pre_exec` makes `std` fall back from `posix_spawn` to `fork`, which is slower for a large parent; measure before choosing |
| Safe helper: run a tiny first-party binary (or Sorite itself in a hidden mode) that calls the safe `rustix::process::setsid()` and then the safe `CommandExt::exec` | No `unsafe` in Sorite, no lasting extra process (exec replaces it); one extra exec per task; the helper must be found next to the executable, never on `PATH` |
| Wait for `process_setsid` in `std` | Implemented and unstable; becomes a one-line change when stable |

**Recommendation: no exception.** The benefit is moderate and Linux-centred, and a safe route exists. UP-007 measures it and adopts the safe helper only if the sweep gain is shown; otherwise the limitation stays documented until `std` stabilises the API. E-04 stays Candidate, not recommended.

## 5. Linux allocator tuning

**Evidence.** Phase 2.5 004K measured the **WebView host** on Linux (PSS): after large documents glibc kept about 60–70 MiB of freed arena memory; one arena brought the host from about 200 MiB to 100–112 MiB; `malloc_trim(0)` returned about 52 MiB; fewer arenas raised the 10 MB open-and-close median from 104 to 122–125 ms. [ADR 0028](../adr/0028-rendering-runtime-independence.md) kept the default allocator and ruled out allocator configuration on that benchmark alone; P4H-006 plans a controlled evaluation.

Since then the target frontend changed to the native workbench (ADR 0044). No measurement exists for its process, under concurrent indexing and typing.

**Options, in the order ADR 0064 requires.**

Memory is compared with each platform's own metric (ADR 0064 section 8): PSS on Linux, private bytes and peak working set on Windows, physical footprint on macOS.

1. **Do nothing or allocate less**: large-document paths may simply allocate less.
2. **`GLIBC_TUNABLES`** (`glibc.malloc.arena_max`, `trim_threshold`, `mmap_threshold`) set by the launcher (desktop file, AppImage run script, Flatpak manifest). No code and no `unsafe`; affects only glibc Linux; must not leak into child processes (remove it from supervised environments, which already use an allowlist).
3. **A replacement allocator** (mimalloc) as `#[global_allocator]`: safe code in Sorite, a reviewed dependency with C code and its own `unsafe`; covers every platform consistently.
4. **`mallopt` / `malloc_trim` through FFI**: a few `unsafe` calls, glibc only (not musl), process-wide.

**Recommendation: no exception now.** Fold the policy into P4H-006 (UP-008): options 1 to 3 are measured first on the native workbench with the reproducible benchmark ADR 0064 section 8 requires. E-05 becomes a real candidate only if option 4 beats them by a meaningful margin on that benchmark. Typing latency and startup must not regress.

## 6. The existing `ide-private-file` exception

**Today.** Approved by the owner on 2026-12-11 inside ADR 0063. A leaf crate (no workspace dependencies); `unsafe_code = "deny"`, `#[allow(unsafe_code)]` on the Windows module only; `clippy::undocumented_unsafe_blocks = "deny"`; about 15 FFI calls (`OpenProcessToken`, `GetTokenInformation`, `SetEntriesInAclW`, `SetNamedSecurityInfoW`, `GetNamedSecurityInfoW`, ACL inspection). Every block has a `SAFETY` comment. Tests (`tests/owner_only.rs`) widen the access list every way `icacls` can and check detection and repair.

Checked for this review: `cargo clippy --target x86_64-pc-windows-gnu -p ide-private-file --all-targets -- -D warnings` is clean.

**Gaps against ADR 0064.**

1. **CI does not lint it.** The Windows CI job builds and tests; clippy runs on Linux only, where the module is not compiled. The `undocumented_unsafe_blocks` rule is therefore not enforced by CI for the only code it applies to.
2. **Two blocks contain two unsafe operations each** (`clippy::multiple_unsafe_ops_per_block`), which section 5 of the ADR forbids.
3. **The access list is set by path** (`SetNamedSecurityInfoW`). The caller already creates the temporary file exclusively and restricts it before writing, and the folder belongs to the user, so this is low risk. Setting it through the open handle (`SetSecurityInfo` on a handle opened with `WRITE_DAC`) removes the path step entirely, and the API can take `&File`.
4. **The module lacks the `# Safety` section** (ownership of the token and descriptor buffers, thread safety).

**Safe alternatives, re-checked.** Keeping secrets only under the user profile (folders there already have an owner-only list) was 018 as first delivered; it fails when the configuration folder is elsewhere and cannot check the list. Running `icacls` is safe but parses localised output and starts a process for each save. A maintained safe crate for Windows access lists was not found in the tree; adding one would move the `unsafe` rather than remove it.

**Sunset.** ADR 0063 says the crate goes when the credential store arrives in Phase 3 036. The 036 amendment keeps the private file as a fallback "where no store is available". On Windows, Credential Manager is always present, so the Windows branch of the fallback should be dropped when 036 lands; then the exception can retire and Unix keeps its safe `0600` path.

**Recommendation: keep as Approved (temporary)**, fix the gaps in UP-003.

**Owner decision 2026-12-11:** the temporary approval stands; handle-based access-list operations, with verification through the same handle where appropriate, are approved (gap 3). The exception retires when Phase 3 036 replaces the Windows secrets file, and Sorite must not fall back silently to weaker secret storage: if the Windows credential store cannot be used, secrets are refused with a visible error. The 036 package is amended accordingly in UP-001.

## Dependency reductions

| Possible change | Effect | Recommendation |
|---|---|---|
| Replace `win32job` with own job calls in `ide-sys` | Removes one crate; `windows` stays (accesskit, fontique) | No: trades a reviewed safe wrapper for more `unsafe` |
| Use `winapi-util` (already present) for Windows file identity | No new crate | Yes, in UP-005 |
| `ide-sys` on `windows-sys` 0.61 (already used by `ide-private-file`) | No new version | Yes |
| Merge `ide-private-file` into `ide-sys` | One fewer crate | No: it is temporary; leave it until it retires |
| `rustix` for Unix primitives (already present) | No new crate | Yes, as today |
