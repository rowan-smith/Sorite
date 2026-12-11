# 0064: Unsafe Rust exception policy

- Status: Accepted by the owner on 2026-12-11 (in principle at 08:42Z with amendments; revised text, register, review and queue accepted at 09:21Z)
- Date: 2026-12-11
- Enforcement: in force on the integration branch from 2026-12-11 with UP-001 to UP-003 (policy lints in every workspace, `unsafe-exceptions.toml`, `tools/ci/unsafe_check.py`, Clippy on Windows and macOS for every Rust change, a `CI result` that fails when a selected job is skipped). Results: [validation ledger](../roadmap/phase-3-validation.md#unsafe-policy-up-001-to-up-003).
- Supersedes: the sentence "`unsafe` is forbidden in workspace crates" in [ADR 0001](./0001-rust-workspace-boundaries.md), the first Rust rule in the [coding standards](../development/coding-standards.md), and the exception paragraph of [ADR 0063](./0063-run-configurations.md) (re-homed as register entry E-01). Nothing else in those documents changes.

## Context

Since the MVP every first-party crate has forbidden `unsafe` (`unsafe_code = "forbid"` in the root `Cargo.toml` and in each WebView workspace crate). That keeps undefined behaviour from being introduced by Sorite's own code in the core, editor, language services and UI. It does not make the whole application free of memory-safety bugs: Sorite still depends on the standard library, third-party crates with their own `unsafe` and C code, the compiler, WebView and GPU drivers, and the operating system. The rule limits what Sorite adds to that surface, and it should keep doing so.

A blanket ban also has a cost. Several platform guarantees stop short on one operating system because the safe standard library does not expose the primitive and no existing dependency wraps it. The [limitations review](../roadmap/unsafe-exception-review.md) lists them: the Windows job-assignment race, path-based saves and reads on Windows, Unix session ownership, and glibc allocator tuning. On 2026-12-11 the owner made the first exception (`ide-private-file`, Windows access lists) inside ADR 0063, ahead of a general policy.

A one-off exception per ADR does not scale and is not enforced by CI beyond that crate's own lints. This ADR replaces the ban with a narrow, enforced exception process.

## Decision

### 1. Safe Rust stays the default and is mandatory where it matters most

`unsafe_code = "forbid"` stays the default for every first-party crate in every Cargo workspace. No exception may be granted in the application, `ide-core`, language services and language crates, the editor and text model, the UI (native workbench, WebView workbench and hosts), extensions, AI, version control, or any general business logic. Those crates keep `forbid`, which cannot be lowered locally. They use an exception only through its safe interface.

### 2. What can justify an exception

An exception must show at least one meaningful benefit:

| Category | Example | Evidence required |
|---|---|---|
| Correctness | Closing a race that leaves processes running or loses a write | A test or a written construction that shows the defect exists and that the exception closes it |
| Security | Owner-only file access on Windows | The threat, and the guarantee the safe version cannot give |
| Maintainability | Replacing a large or unmaintained dependency with a few audited calls | Dependency weight and review cost before and after |
| Performance | Allocator tuning | Reproducible benchmark (section 8) on the affected workload |

It must also show that the benefit cannot reasonably be had another way. The proposal walks these alternatives, in order, and says why each falls short:

1. Safe `std` on the pinned toolchain, including a different design of the safe code.
2. An unstable `std` API that will stabilise soon enough to wait for.
3. A dependency already in `Cargo.lock` that exposes a safe interface.
4. A new, maintained dependency with a safe interface (normal [dependency review](../development/dependencies.md)).
5. A small first-party helper process written in safe Rust.
6. Accepting and documenting the limitation.

**Never acceptable:** `unsafe` to get around the borrow checker, to skip a bounds check or a copy without benchmark evidence, to silence `Send`/`Sync` errors with `unsafe impl`, `static mut`, transmutes for convenience, or any other minor implementation inconvenience.

### 3. Isolation and scope of an approval

- Exceptions live in **leaf platform crates** that depend on no workspace crate: today `ide-private-file`, and one proposed crate, `ide-sys`, with one module per register entry.
- **An approval covers named modules and named operations, never a whole crate.** The register lists, per entry, the module paths and the foreign functions or other unsafe operations it may use. Adding a module to `ide-sys`, a new operation to an approved module, or a new platform needs the owner's explicit approval first, recorded in the register. Being inside `ide-sys` grants nothing by itself.
- In an exception crate, `unsafe_code = "deny"` applies to the whole crate and `#[allow(unsafe_code)]` is placed on the registered module only, never at crate level.
- Each module is compiled only for the platforms it serves (`#[cfg(...)]`). Every other platform builds the safe path or fails closed, as today.
- Where a safe fallback exists (usually today's behaviour), it stays compiled and tested on the affected platform, so it cannot rot and an exception can be suspended quickly (section 9).
- ADR 0001 still requires an ADR for a new crate; this ADR covers `ide-sys`.

### 4. Safe interfaces

- The public API is safe. A `pub unsafe fn` crossing a crate boundary needs its own approval in the register.
- Public signatures use owned and borrowed OS types from `std` (`OwnedHandle`, `BorrowedHandle`, `OwnedFd`, `BorrowedFd`, `Path`, `File`, `Child`), never raw pointers, raw handles or integers standing for handles.
- The interface is sound: no sequence of safe calls, from any number of threads, can cause undefined behaviour. Errors are `io::Error` or a typed error; nothing panics across FFI.

### 5. Documentation of every exception

- **Module documentation** has a `# Safety` section stating the invariants, who owns each handle, pointer or buffer and when it is released, lifetime requirements, concurrency assumptions (thread safety, reentrancy, signal safety), the minimum OS version and filesystem assumptions, and how every failure path cleans up.
- **Every `unsafe` block** has a `// SAFETY:` comment saying why that block meets the API's preconditions. One unsafe operation per block.
- **Every `unsafe fn`** (private ones too) has a `# Safety` doc section, and its body still marks each unsafe operation.

### 6. Enforcement

**The compiler is the primary enforcement.** Lints are enforced by `rustc` and Clippy in CI with `-D warnings`; the source scanner below is a supplementary check for what lints cannot see.

| Lint | Level |
|---|---|
| `unsafe_code` | `forbid` in every first-party crate; `deny` plus module-level `allow` only in registered crates |
| `unsafe_op_in_unsafe_fn` | `deny` |
| `clippy::undocumented_unsafe_blocks` | `deny` |
| `clippy::missing_safety_doc` | `deny` |
| `clippy::multiple_unsafe_ops_per_block` | `deny` |
| `clippy::unnecessary_safety_comment`, `clippy::unnecessary_safety_doc` | `deny` |

For the lints to be the real control, CI must make sure they reach all code:

- **Every crate gets them.** Each first-party crate in every Cargo workspace (root, the WebView workspaces, `experiments/native-frontend`, tools) either inherits `[lints] workspace = true` or carries the same table. This review found two gaps: `tools/perf` (a root workspace member) does not inherit the workspace lints, and the `experiments/native-frontend` workspace has no lint table. Test fixtures that are sample projects for language tools are not Sorite code and are excluded by name.
- **Every platform and feature set is compiled.** Code behind `#[cfg(windows)]` or `#[cfg(target_os = "macos")]` is invisible to a Linux run, and the Windows and macOS CI jobs only build today. Clippy runs on Linux, Windows and macOS runners for every crate with platform-conditional code, with the feature combinations CI already uses plus `--all-features` where features are additive.
- **Macros and generated code.** `unsafe` produced by a local `macro_rules!`, an external macro or a proc macro, and code generated by a build script and pulled in with `include!`, is compiled in the crate and linted there. First-party proc-macro and build-script crates are themselves subject to `forbid`. The boundary check's tests include a seeded case of each kind to prove the lint fires.
- **No lint overrides.** Lints may not be lowered with `allow`, `expect`, `-A`, `--cap-lints`, `RUSTFLAGS` or `.cargo/config.toml` outside a registered module.

**Supplementary boundary check** (ticket UP-002), required on every push:

- A machine-readable register, `unsafe-exceptions.toml` at the repository root (an operational file like `deny.toml`), mirrors the human-readable register: id, status, crate, module paths, allowed operations, platforms, approval date and source, ADR.
- It fails if any first-party crate in any Cargo workspace does not resolve to `unsafe_code = "forbid"` (or `deny` for a registered crate).
- It fails on `unsafe` blocks, functions, traits, `impl`s, `unsafe extern`, unsafe attributes (`#[unsafe(no_mangle)]` and others) and lint overrides outside a registered module, scanning libraries, binaries, tests, examples, benches, build scripts and tools, and on foreign imports in a registered module that are not in its allowed operations.
- It fails if a Sorite patch to vendored code (`apps/desktop-web/patches/*.patch`) adds `unsafe` without a register entry.
- It fails if a register entry points at a missing file, or if a Candidate or Retired entry has code.
- It is text-based and can miss things the compiler sees (and the reverse); it never replaces the lints.

**Mandatory owner review** cannot rest on `CODEOWNERS` alone. Changes to the register, to registered modules, to lint tables, to the workflows and to the check itself reach the default branch only through a pull request that the owner merges, with one stable aggregate check (`CI result`) required by the repository ruleset. That check fails when any job the change requires (including platform-specific Clippy and the boundary check) was skipped, so it cannot report success on missing validation. Owner approval and independent review are procedural and recorded; GitHub does not separate the owner's identity from Claude sessions that use the owner's credentials. The current repository configuration and its limits are recorded in the [register](../development/unsafe-exceptions.md#how-owner-review-is-enforced).

### 7. Tests

Each exception has platform tests that run on the real operating system in CI (`windows-latest`, `macos-latest`, Linux):

- Success paths and **failure paths**: missing files, access denied, invalid handles, injected system-call failures where the design allows.
- **Resource cleanup**: handles, descriptors, memory from the OS allocator and child processes are released on every path, checked by counting before and after (without `unsafe` in the tests).
- **Concurrency**: the safe API used from several threads at once.
- **The guarantee itself**: a deterministic or high-iteration test for the race or property the exception exists for. A guarantee is not claimed until such a test or a reproducible demonstration shows it.
- **The fallback**: the retained safe path keeps its own tests on the same platform.
- Miri runs any pure-Rust `unsafe` (Miri cannot execute FFI); FFI is covered by the platform tests above.

Test targets are classified in `tools/ci/test-tiers.toml` so they run in the push tier when the crate changes.

### 8. Benchmarks for performance exceptions

A performance exception needs a committed, reproducible benchmark: a fixed corpus or generator, the command to run it, the environment recorded, latency as p50 and p95 at least, and the safe baseline measured in the same run. Memory is measured with the platform's own metric: PSS from `smaps_rollup` on Linux, private bytes (commit) and peak working set on Windows, physical footprint on macOS; each result names its metric. Benefit must be shown on the workload the exception targets and must not regress typing latency or startup. Per AGENTS.md these numbers are evidence for approval and re-review, never a CI gate.

### 9. Approval, register and lifecycle

- The [unsafe exception register](../development/unsafe-exceptions.md) is the human-readable record; `unsafe-exceptions.toml` is its CI mirror. Both change in the same commit.

```mermaid
stateDiagram-v2
  [*] --> Candidate
  Candidate --> ApprovedInPrinciple: owner approves the case
  ApprovedInPrinciple --> Approved: implemented, independent soundness review, owner confirms
  Candidate --> Approved: owner approves with evidence
  Approved --> Suspended: defect or doubt
  Suspended --> Approved: fixed, re-reviewed, owner re-approves
  Approved --> Retired
  Suspended --> Retired
```

- **Candidate**: evaluated, not approved. No code.
- **Approved in principle**: the owner accepts the case; code may be written on a branch and must pass the independent soundness review before the entry becomes Approved and the code ships.
- **Approved**: owner approval recorded with date and source; code may ship.
- **Suspended**: the module is switched off for product builds after a defect or doubt. Callers use the retained safe fallback (section 3); the module is compiled only under a Cargo feature that no product build enables, and the boundary check fails if a product crate enables it. CI still lints and tests the suspended module in a dedicated job, so the fix stays checked. Return to Approved needs the fix, a new independent review and the owner's re-approval. An exception without a safe fallback is suspended by retiring it or by failing closed, as its register entry says.
- **Retired**: code removed in the same commit as the status change.
- Approval needs the owner's explicit decision, recorded with date and source, and a review by someone who did not write the code (a separate review session counts).
- Every Approved entry has an **exit condition** (for example "when `std` stabilises `process_setsid`") and is re-reviewed at each phase checkpoint and whenever the toolchain or a dependency changes the alternatives. If the benefit no longer holds, the exception is retired.
- A soundness defect in an exception is a P0: the exception is suspended, fixed and re-reviewed.
- New lints and the fixes they require land together: a change that turns a lint on also fixes every existing finding on every target platform in the same commit or pull request, so the integration branch is never knowingly left failing.

### 10. Third-party code

Dependencies keep their own `unsafe`; the [dependency rules](../development/dependencies.md) already weigh it. Vendored third-party code (the patched Wry in `apps/desktop-web/vendor/wry`) is treated as a dependency. A Sorite-authored patch that adds or changes `unsafe` in vendored code needs a register entry; the current Wry patch adds none.

## Alternatives considered

- **Keep the blanket ban.** Simplest and safest for the core, but leaves the Windows process and save limitations permanently, and the first exception (E-01) already happened outside any process.
- **Allow `unsafe` anywhere with review.** Rejected: review alone does not keep `unsafe` out of the core.
- **Push all platform code to dependencies.** Preferred where a maintained safe wrapper exists (`rustix`, `win32job`, `portable-pty`, `winapi-util`), and the alternatives order above makes it the first choice. Rejected as the only route: some primitives have no maintained wrapper, and a large dependency for six calls costs more review than the calls.
- **One exception crate per primitive.** Rejected: crate proliferation (ADR 0001) for a few hundred lines. One `ide-sys` crate with approvals per module and per operation keeps the isolation without the crates.
- **A source scanner as the main control.** Rejected by the owner: text scanning misses macro expansion, generated code and conditional compilation. The compiler lints are primary.

## Consequences

- The core, editor, language services, UI and business logic remain `forbid`; nothing there becomes weaker.
- Lints get stricter everywhere, two crates and one workspace gain lints they lacked, and Windows and macOS code gets linted in CI for the first time.
- The register is a new artefact to maintain, and every exception carries a re-review cost at each phase checkpoint.
- Decisions at acceptance: E-01 Approved (temporary, handle-based rework approved); E-02 Approved in principle; E-03 conditional and unapproved until UP-005 shows the need; E-04 and E-05 unapproved. Tickets UP-001 to UP-008 in `/next-impl/unsafe-policy/` are approved with the amendments below.

## Validation

- The boundary check passes on every push and fails on its seeded violations (an `unsafe` block in a forbidden crate, an unregistered `allow`, a lint override, unsafe from a macro and from generated code, a register entry without code, a suspended feature enabled in a product crate).
- Clippy with the lints above is clean for every first-party crate on Linux, Windows and macOS runners.
- Each Approved entry has the tests of section 7 running in CI, and performance entries have the benchmark of section 8 recorded in the ledger.

## Owner decision (2026-12-11)

Approved in principle by the owner on 2026-12-11 (08:42Z), in thread "Define unsafe Rust exception policy". Approved: the general policy, the leaf platform crate architecture, the explicit register, cross-platform lint enforcement, the safety documentation and testing requirements, and the evidence-based approval process.

Exception decisions:

- **E-01:** keep the existing temporary approval. Investigating and implementing handle-based access-list operations, with verification through the same handle where appropriate, is approved. Retire the exception when Phase 3 036 replaces the Windows secrets file; never fall back silently to weaker secret storage.
- **E-02:** approved in principle, subject to implementation and an independent soundness review.
- **E-03:** conditional and unapproved until UP-005 demonstrates the need.
- **E-04:** unapproved; prefer safe alternatives.
- **E-05:** unapproved; requires the Phase 4H allocator evaluation and reproducible evidence.

Amendments, all applied above or in the register, review and tickets:

1. Approval covers specific modules and operations, not crates; expanding `ide-sys` beyond its registered scope needs explicit approval (section 3).
2. Compiler lints are the primary enforcement and the scanner is supplementary, accounting for macros, generated code, conditional compilation, lint overrides, vendored patches and every Cargo workspace (section 6).
3. Mandatory owner review is enforced through repository rulesets, not `CODEOWNERS` alone; configuration limits are reported (section 6 and the register).
4. E-02 validation covers thread identity, preservation of the caller's creation flags, suspension counts, nested job objects, failure cleanup and the parent dying during creation; the `portable-pty` limitation stays an explicit follow-up (UP-004).
5. UP-005 tests whether held directory handles prevent in-place reparse-point changes, not only renames and deletions; no race is claimed closed until demonstrated; security-sensitive reads fail closed.
6. E-03 requires crash recovery, interruption between steps, metadata preservation, protection against concurrent writers and recovery of retained backups, and distinguishes data preservation from atomic publication (UP-006).
7. Suspended exceptions, retained fallbacks and CI are defined (sections 3 and 9).
8. UP-002 and UP-003 are coordinated so new lints never knowingly leave the integration branch failing (section 9, UP-002).
9. Wording no longer implies safe Rust makes the whole application free of memory-safety bugs (Context).
10. Memory evidence uses each platform's own metric (section 8).

On 2026-12-11 at 09:21Z the owner accepted the revised ADR, register, review and queue without further planning review, and added to UP-002: required checks must not report success when applicable validation was skipped; one stable aggregate CI result over all required jobs; `CODEOWNERS` for workflows, lint configuration, the register and enforcement tooling; the exact ruleset change documented for the owner; procedural owner approval distinguished from technically enforced approval, with no claim of identity separation. The bypass and single-maintainer limits are acknowledged; no extra repository administration is to be added to work around them.

Scheduling: UP-001, UP-002 and UP-003 together at the next safe integration point; UP-004 and UP-005 alongside Phase 3 hardening; UP-006 gated on UP-005's findings and separate approval; UP-007 investigative; UP-008 amends the existing Phase 4H evaluation. None of it interrupts the current Phase 3 package or the native frontend work, and shared crates are never changed by two queues at once.
