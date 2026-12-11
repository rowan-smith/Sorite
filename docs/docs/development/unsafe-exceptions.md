# Unsafe exception register

**Status: proposed with [ADR 0064](../adr/0064-unsafe-rust-exception-policy.md); becomes binding when the owner accepts it.** Until then the rule in the [coding standards](./coding-standards.md) stands, with E-01 as the one approved exception (ADR 0063).

This is the list of every place where first-party Rust may use `unsafe`. Anything not listed here as **Approved** must not contain `unsafe`. The CI mirror is `unsafe-exceptions.toml` at the repository root (added by ticket UP-002); both change in the same commit, and the owner reviews every change.

:::warning[Never in these areas]

No exception can be granted in the application, `ide-core`, language services, the editor and text model, the UI, extensions, AI, version control or general business logic. Those crates keep `unsafe_code = "forbid"` and use exceptions only through their safe APIs.

:::

## Entries

| Id | Exception | Location | Platforms | Category | Status |
|---|---|---|---|---|---|
| E-01 | Owner-only access list for the run secrets file | `crates/ide-private-file`, module `imp` (Windows) | Windows | Security | **Approved** 2026-12-11 (temporary) |
| E-02 | Suspended start before job assignment | `crates/ide-sys`, module `windows::job` (proposed) | Windows | Correctness | Candidate, recommended |
| E-03 | Handle-based save publication | `crates/ide-sys`, module `windows::fs` (proposed) | Windows | Correctness (data integrity) | Candidate, conditional on UP-005 |
| E-04 | Session ownership through `pre_exec` + `setsid` | none | Unix | Correctness | Candidate, not recommended (safe helper or `std` first) |
| E-05 | glibc `mallopt` / `malloc_trim` | none | Linux (glibc) | Performance | Candidate, not recommended (P4H-006 safe options first) |

The reasoning for each is in the [limitations review](../roadmap/unsafe-exception-review.md).

### E-01: owner-only access list (`ide-private-file`)

- **Why.** On Windows a file inherits its folder's access list, which outside the profile often lets every user read it. The run secrets file (ADR 0063) needs a protected list with one entry for the current user, and checking it needs the same calls. No safe API exists in `std` or the tree.
- **Safe interface.** `restrict_to_owner(&Path)`, `is_owner_only(&Path)`; Unix uses safe `0600`.
- **Invariants.** Token handle closed exactly once; `TOKEN_USER` buffer aligned for its type and outliving the SID pointer into it; `LocalFree` exactly once for system-allocated lists and descriptors (RAII guard); the ACE is read only after its header says `ACCESS_ALLOWED_ACE`. No global state; safe from several threads (tested).
- **Tests.** `crates/ide-private-file/tests/owner_only.rs` on Windows CI: one full-access entry, every `icacls` widening detected and repaired, inherited folder access not leaking, reduced owner access not reported private, missing path, many files, threads.
- **Open gaps** (UP-003): Windows clippy not run in CI; two blocks with two unsafe operations; access list set by path rather than through the handle; module `# Safety` section missing.
- **Approved by** the owner, 2026-12-11 (ADR 0063, Phase 3 018). **Exit:** retire when Phase 3 036 stores secrets in Windows Credential Manager; the Windows fallback file is then dropped.
- **Re-review:** at the next phase checkpoint and when 036 lands.

### E-02: suspended start before job assignment (proposed)

- **Why.** A supervised child can start a grandchild before it is assigned to its kill-on-close job; that grandchild escapes and outlives the IDE. npm `.cmd` language-server shims hit this window by design.
- **Shape.** `std::process::Command` with `CREATE_SUSPENDED` (safe), job assignment with `win32job` (safe), then resume the single primary thread found with a Toolhelp snapshot (`unsafe`, about six calls). On failure the child is killed before it ever runs.
- **Safe interface.** `spawn_in_job(&mut Command) -> io::Result<(Child, Job)>`; no raw handles in the signature.
- **Alternatives rejected.** `raw_attribute` (unstable and itself `unsafe`); a permanent launcher process per child; own `CreateProcessW`.
- **Exit.** Retire if `std` gains a safe way to start a child inside a job.

### E-03: handle-based save publication (proposed, conditional)

- **Why.** On Windows another program saving by rename can slip in between Sorite's content check and its rename and lose a change; Linux and macOS already prevent this with an exchange.
- **Shape.** After the safe parent pinning of UP-005, rename the verified target by handle to a backup name in the pinned folder, publish without replacing, remove the backup after an identity check, restore it by handle on conflict. NTFS and ReFS only; other filesystems keep today's protocol.
- **Condition.** Approved only if UP-005 confirms the safe mitigations leave the rename-over race open.

### E-04 and E-05 (not recommended)

Kept as Candidate so the decision and its evidence stay visible. E-04 is reconsidered if the safe helper in UP-007 proves unworkable and `std` has not stabilised `process_setsid`. E-05 is reconsidered only if P4H-006 shows `mallopt` or `malloc_trim` clearly beating launcher tunables and a replacement allocator on the native workbench, with the benchmark ADR 0064 requires.

## Adding or changing an entry

1. Write the case under ADR 0064 section 2: benefit, evidence, and why each safer alternative falls short.
2. Add the entry here and in `unsafe-exceptions.toml` as **Candidate**.
3. Get the owner's explicit approval; record the date and where it was given. Only then may code land.
4. The change carries the module's `# Safety` documentation, the tests of ADR 0064 section 7 and, for performance, the benchmark of section 8.
5. An independent review (someone who did not write it) reads every `unsafe` block before merge.

Retiring an entry removes the code and marks the entry **Retired** with the date, in the same commit.
