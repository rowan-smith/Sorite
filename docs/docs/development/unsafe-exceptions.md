# Unsafe exception register

**Status: in force under [ADR 0064](../adr/0064-unsafe-rust-exception-policy.md), accepted in principle by the owner on 2026-12-11 with amendments.** The CI mirror (`unsafe-exceptions.toml`) and the boundary check arrive with ticket UP-002; until then this page is the record and the existing crate lints are the enforcement.

This is the list of every place where first-party Rust may use `unsafe`. **An approval covers the named modules and operations only, never the crate around them.** Anything not listed here as Approved must not contain `unsafe` in shipped code.

:::warning[Never in these areas]

No exception can be granted in the application, `ide-core`, language services, the editor and text model, the UI, extensions, AI, version control or general business logic. Those crates keep `unsafe_code = "forbid"` and use exceptions only through their safe APIs.

:::

## Entries

| Id | Exception | Module | Platforms | Category | Status |
|---|---|---|---|---|---|
| E-01 | Owner-only access list for the run secrets file | `crates/ide-private-file/src/lib.rs`, module `imp` (Windows) | Windows | Security | **Approved** 2026-12-11, temporary |
| E-02 | Suspended start before job assignment | `crates/ide-sys/src/windows/job.rs` (proposed) | Windows | Correctness | **Approved in principle** 2026-12-11 |
| E-03 | Handle-based save publication | `crates/ide-sys/src/windows/fs.rs` (proposed) | Windows | Correctness (data integrity) | Candidate, conditional, **unapproved** |
| E-04 | Session ownership through `pre_exec` + `setsid` | none | Unix | Correctness | Candidate, **unapproved** |
| E-05 | glibc `mallopt` / `malloc_trim` | none | Linux (glibc) | Performance | Candidate, **unapproved** |

The reasoning for each is in the [limitations review](../roadmap/unsafe-exception-review.md). Statuses are defined in ADR 0064 section 9.

### E-01: owner-only access list (`ide-private-file`)

- **Why.** On Windows a file inherits its folder's access list, which outside the profile often lets every user read it. The run secrets file (ADR 0063) needs a protected list with one entry for the current user, and checking it needs the same calls. No safe API exists in `std` or the tree.
- **Approved operations today:** `OpenProcessToken`, `GetCurrentProcess`, `CloseHandle`, `GetTokenInformation(TokenUser)`, `IsValidSid`, `SetEntriesInAclW`, `SetNamedSecurityInfoW`, `GetNamedSecurityInfoW`, `GetSecurityDescriptorControl`, `GetAclInformation`, `GetAce`, `EqualSid`, `LocalFree`, and reads of the ACE header and `ACCESS_ALLOWED_ACE` fields.
- **Approved change (UP-003):** handle-based operations: `SetSecurityInfo` and `GetSecurityInfo` on a `File` opened with `WRITE_DAC`/`READ_CONTROL`, verifying through the same handle that the list was applied. The path-based calls are removed once callers pass the handle, where no caller still needs a path.
- **Safe interface.** `restrict_to_owner(&Path)`, `is_owner_only(&Path)` (handle-taking forms added by UP-003); Unix uses safe `0600`.
- **Invariants.** Token handle closed exactly once; `TOKEN_USER` buffer aligned for its type and outliving the SID pointer into it; `LocalFree` exactly once for system-allocated lists and descriptors (RAII guard); the ACE is read only after its header says `ACCESS_ALLOWED_ACE`. No global state; safe from several threads (tested).
- **Tests.** `crates/ide-private-file/tests/owner_only.rs` on Windows CI: one full-access entry, every `icacls` widening detected and repaired, inherited folder access not leaking, reduced owner access not reported private, missing path, many files, threads.
- **Open gaps** (UP-003): Windows clippy not run in CI; two blocks with two unsafe operations each; access list set by path; module `# Safety` section missing.
- **Fallback.** None weaker: if the access list cannot be set or verified, no secret is written (as today).
- **Exit.** Retire when Phase 3 036 stores Windows secrets in Credential Manager and removes the Windows secrets file. If the credential store is unavailable on Windows, secrets are refused with a visible error; Sorite never falls back silently to weaker storage.
- **Approved by** the owner, 2026-12-11 (ADR 0063, Phase 3 018), confirmed with the handle-based rework in ADR 0064's owner decision. **Re-review:** next phase checkpoint, and when 036 lands.

### E-02: suspended start before job assignment

- **Why.** A supervised child can start a grandchild before it is assigned to its kill-on-close job; that grandchild escapes and outlives the IDE. npm `.cmd` language-server shims hit this window by design.
- **Shape.** `std::process::Command` with `CREATE_SUSPENDED` added to the caller's flags (safe), job assignment with `win32job` (safe), then resume the single primary thread.
- **Operations that may be approved:** `CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD)`, `Thread32First`, `Thread32Next`, `OpenThread(THREAD_SUSPEND_RESUME)`, `ResumeThread`, `CloseHandle`. Anything else needs a new approval.
- **Safe interface.** `spawn_in_job(&mut Command) -> io::Result<(Child, Job)>`; no raw handles in the signature.
- **Conditions before it becomes Approved** (UP-004): implementation, the validation list in UP-004 (thread identity, creation-flag preservation, suspension counts, nested jobs, failure cleanup, parent dying during creation), and an independent soundness review.
- **Fallback.** Today's spawn-then-assign path, kept compiled and tested.
- **Known gap kept open.** Terminals spawned by `portable-pty` keep the race; tracked as an explicit follow-up.
- **Exit.** Retire if `std` gains a safe way to start a child inside a job.

### E-03: handle-based save publication (conditional, unapproved)

- **Why.** On Windows another program saving by rename can slip in between Sorite's content check and its rename and lose a change; Linux and macOS already prevent this with an exchange.
- **Shape.** After the safe parent pinning of UP-005, rename the verified target by handle to a backup name in the pinned folder, publish without replacing, remove the backup after an identity check, restore it by handle on conflict. This preserves data; it is **not** atomic publication (the name is briefly absent). NTFS and ReFS only.
- **Condition.** Proposed for approval only if UP-005 demonstrates that the safe mitigations leave the race open, and only with the requirements in UP-006 (crash recovery, interruption between steps, metadata preservation, concurrent writers, backup recovery).

### E-04 and E-05 (unapproved)

Kept as Candidate so the decision and its evidence stay visible. E-04: safe alternatives are preferred (UP-007); reconsidered only if they prove unworkable and `std` has not stabilised `process_setsid`. E-05: reconsidered only through the Phase 4H allocator evaluation (P4H-006, amended by UP-008) with reproducible evidence that `mallopt` or `malloc_trim` clearly beats launcher tunables and a replacement allocator.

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
| Required status checks | **None** in the ruleset |
| `CODEOWNERS` file | **None**, so "code-owner review" has nothing to enforce |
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

The owner has acknowledged the bypass and single-maintainer limits (2026-12-11); no extra repository administration is added to work around them. UP-002 adds `CODEOWNERS` for the workflows, lint configuration, this register and the enforcement tooling, and writes here the exact ruleset change for the owner (require the `CI result` check) once the check exists. Repository settings are the owner's to change; sessions only verify them read-only.
