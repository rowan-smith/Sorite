# 0064: Unsafe Rust exception policy

- Status: Proposed
- Date: 2026-12-11
- Supersedes: the sentence "`unsafe` is forbidden in workspace crates" in [ADR 0001](./0001-rust-workspace-boundaries.md), the first Rust rule in the [coding standards](../development/coding-standards.md), and the exception paragraph of [ADR 0063](./0063-run-configurations.md) (re-homed as register entry E-01). Nothing else in those documents changes.

## Context

Sorite has forbidden `unsafe` in every first-party crate since the MVP (`unsafe_code = "forbid"` in the root `Cargo.toml` and in each WebView workspace crate). That rule kept the core, editor, language services and UI free of memory-safety bugs, and it should keep doing so.

A blanket ban also has a cost. Several platform guarantees stop short on one operating system because the safe standard library does not expose the primitive and no existing dependency wraps it. The [limitations review](../roadmap/unsafe-exception-review.md) lists them: the Windows job-assignment race, path-based saves and reads on Windows, Unix session ownership, and glibc allocator tuning. On 2026-12-11 the owner made the first exception (`ide-private-file`, Windows access lists) inside ADR 0063, ahead of a general policy.

A one-off exception per ADR does not scale and is not enforced by CI beyond that crate's own lints. This ADR replaces the ban with a narrow, enforced exception process.

## Decision

### 1. Safe Rust stays the default and is mandatory where it matters most

`unsafe_code = "forbid"` stays the workspace default. No exception may be granted in the application, `ide-core`, language services and language crates, the editor and text model, the UI (native workbench, WebView workbench and hosts), extensions, AI, version control, or any general business logic. Those crates keep `forbid`, which cannot be overridden locally. They use an exception only through its safe interface.

### 2. What can justify an exception

An exception must show at least one meaningful benefit:

| Category | Example | Evidence required |
|---|---|---|
| Correctness | Closing a race that leaves processes running or loses a write | A test or a written construction that shows the defect exists and that the exception closes it |
| Security | Owner-only file access on Windows | The threat, and the guarantee the safe version cannot give |
| Maintainability | Replacing a large or unmaintained dependency with a few audited calls | Dependency weight and review cost before and after |
| Performance | Allocator tuning | Reproducible benchmark (section 6) on the affected workload |

It must also show that the benefit cannot reasonably be had another way. The proposal walks these alternatives, in order, and says why each falls short:

1. Safe `std` on the pinned toolchain, including a different design of the safe code.
2. An unstable `std` API that will stabilise soon enough to wait for.
3. A dependency already in `Cargo.lock` that exposes a safe interface.
4. A new, maintained dependency with a safe interface (normal [dependency review](../development/dependencies.md)).
5. A small first-party helper process written in safe Rust.
6. Accepting and documenting the limitation.

**Never acceptable:** `unsafe` to get around the borrow checker, to skip a bounds check or a copy without benchmark evidence, to silence `Send`/`Sync` errors with `unsafe impl`, `static mut`, transmutes for convenience, or any other minor implementation inconvenience.

### 3. Isolation

- Exceptions live in **leaf platform crates** that depend on no workspace crate: today `ide-private-file`, and one proposed crate, `ide-sys`, with one module per register entry. A new exception crate needs this ADR's register entry and the owner's approval (ADR 0001 still requires an ADR for a new crate; this ADR covers `ide-sys`).
- In an exception crate, `unsafe_code = "deny"` applies to the whole crate and `#[allow(unsafe_code)]` is placed on the registered module only, never at crate level.
- Each module is compiled only for the platforms it serves (`#[cfg(...)]`). Every other platform builds the safe path or fails closed, as today.
- Where a safe fallback exists (the current behaviour), it stays compilable, so an exception can be switched off quickly if a soundness problem is found.

### 4. Safe interfaces

- The public API is safe. A `pub unsafe fn` crossing a crate boundary needs its own approval in the register.
- Public signatures use owned and borrowed OS types from `std` (`OwnedHandle`, `BorrowedHandle`, `OwnedFd`, `BorrowedFd`, `Path`, `File`, `Child`), never raw pointers, raw handles or integers standing for handles.
- The interface is sound: no sequence of safe calls, from any number of threads, can cause undefined behaviour. Errors are `io::Error` or a typed error; nothing panics across FFI.

### 5. Documentation of every exception

- **Module documentation** has a `# Safety` section stating the invariants, who owns each handle, pointer or buffer and when it is released, lifetime requirements, concurrency assumptions (thread safety, reentrancy, signal safety), the minimum OS version and filesystem assumptions, and how every failure path cleans up.
- **Every `unsafe` block** has a `// SAFETY:` comment saying why that block meets the API's preconditions. One unsafe operation per block.
- **Every `unsafe fn`** (private ones too) has a `# Safety` doc section, and its body still marks each unsafe operation.

### 6. Lints and CI enforcement

Added to `[workspace.lints]` for all crates (they cost nothing in crates where `unsafe` is forbidden, and they apply to exception crates, which copy them):

| Lint | Level |
|---|---|
| `unsafe_code` | `forbid` (unchanged); `deny` plus module-level `allow` only in registered crates |
| `unsafe_op_in_unsafe_fn` | `deny` |
| `clippy::undocumented_unsafe_blocks` | `deny` |
| `clippy::missing_safety_doc` | `deny` |
| `clippy::multiple_unsafe_ops_per_block` | `deny` |
| `clippy::unnecessary_safety_comment`, `clippy::unnecessary_safety_doc` | `deny` |

CI adds an **unsafe boundary check** (proposed ticket UP-002), required on every push:

- A machine-readable register, `unsafe-exceptions.toml` at the repository root (an operational file like `deny.toml`), lists each approved exception: id, crate, module paths, platforms, status, approval date and ADR.
- The check reads every `Cargo.toml` in every Cargo workspace of the repository (root, `apps/desktop-web/src-tauri`, `session-host`, the hosts) and fails if a crate does not resolve to `unsafe_code = "forbid"`, unless the register names it.
- It scans first-party Rust sources (libraries, binaries, tests, examples, benches, build scripts, tools) and fails on `allow(unsafe_code)`, `unsafe` blocks, functions, traits, `impl`s, `unsafe extern` and unsafe attributes (`#[unsafe(no_mangle)]` and others) outside a registered module.
- It fails if a register entry points at a missing file or a retired entry still has code.
- Clippy runs with `-D warnings` for exception crates on **every target platform they compile for** (Linux, Windows, macOS runners), because platform modules are invisible to the Linux clippy run. This closes a gap found in this review: the Windows module of `ide-private-file` is only built, not linted, in CI today.
- Changes to the register, to exception modules or to the check itself require the owner's review (`CODEOWNERS`).

### 7. Tests

Each exception has platform tests that run on the real operating system in CI (`windows-latest`, `macos-latest`, Linux):

- Success paths and **failure paths**: missing files, access denied, invalid handles, injected system-call failures where the design allows.
- **Resource cleanup**: handles, descriptors, memory from the OS allocator and child processes are released on every path, checked by counting before and after.
- **Concurrency**: the safe API used from several threads at once.
- **The guarantee itself**: a deterministic or high-iteration test for the race or property the exception exists for.
- Miri runs any pure-Rust `unsafe` (Miri cannot execute FFI); FFI is covered by the platform tests above.

Test targets are classified in `tools/ci/test-tiers.toml` so they run in the push tier when the crate changes.

### 8. Benchmarks for performance exceptions

A performance exception needs a committed, reproducible benchmark: a fixed corpus or generator, the command to run it, the environment recorded, at least p50 and p95 (memory: PSS and peak), and the safe baseline measured in the same run. Benefit must be shown on the workload the exception targets and must not regress typing latency or startup. Per AGENTS.md these numbers are evidence for approval and re-review, never a CI gate.

### 9. Approval, register and lifecycle

- The [unsafe exception register](../development/unsafe-exceptions.md) is the human-readable record; `unsafe-exceptions.toml` is its CI mirror. Both change in the same commit.
- An exception is **Candidate** (evaluated, not approved), **Approved** (owner approval recorded), **Suspended** (switched off after a defect) or **Retired** (code removed). Only Approved entries may contain code.
- Approval needs the owner's explicit decision, recorded with date and source, and a review by someone who did not write the code (a separate review session counts).
- Every Approved entry has an **exit condition** (for example "when `std` stabilises `process_setsid`") and is re-reviewed at each phase checkpoint and whenever the toolchain or a dependency changes the alternatives. If the benefit no longer holds, the exception is retired.
- A soundness defect in an exception is a P0: the exception is suspended (safe fallback), fixed and re-reviewed.

### 10. Third-party code

Dependencies keep their own `unsafe`; the [dependency rules](../development/dependencies.md) already weigh it. Vendored third-party code (the patched Wry in `apps/desktop-web/vendor/wry`) is treated as a dependency. A Sorite-authored patch that adds or changes `unsafe` in vendored code needs a register entry; the current Wry patch adds none.

## Alternatives considered

- **Keep the blanket ban.** Simplest and safest for the core, but leaves the Windows process and save limitations permanently, and the first exception (E-01) already happened outside any process.
- **Allow `unsafe` anywhere with review.** Rejected: review alone does not keep `unsafe` out of the core, and the core's guarantees are what users rely on.
- **Push all platform code to dependencies.** Preferred where a maintained safe wrapper exists (`rustix`, `win32job`, `portable-pty`, `winapi-util`), and the alternatives order above makes it the first choice. Rejected as the only route: some primitives have no maintained wrapper, and a large dependency for six calls costs more review than the calls.
- **One exception crate per primitive.** Rejected: crate proliferation (ADR 0001) for a few hundred lines. One `ide-sys` crate with one module per entry keeps isolation by module and by register.

## Consequences

- The core, editor, language services, UI and business logic remain `forbid`; nothing there becomes weaker.
- Lints get stricter everywhere, and Windows and macOS code in exception crates gets linted in CI for the first time.
- The register is a new artefact to maintain, and every exception carries a re-review cost at each phase checkpoint.
- Proposed adoption after approval: E-01 stays Approved (temporary); E-02 (Windows suspended start) and E-03 (Windows handle-based save publication, conditional) become implementable; Unix sessions and allocator tuning stay Candidate with safe routes first. See the [review](../roadmap/unsafe-exception-review.md) and tickets UP-001 to UP-008 in `/next-impl/unsafe-policy/`.

## Validation

- The unsafe boundary check passes on every push and fails on a seeded violation in its own tests (an `unsafe` block in a forbidden crate, an unregistered `allow`, a register entry without code).
- `cargo clippy --target` for each platform of each exception crate is clean with the lints above.
- Each Approved entry has the tests of section 7 running in CI, and performance entries have the benchmark of section 8 recorded in the ledger.
