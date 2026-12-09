# PF-006A: Execution-target foundation and the remote-readiness test target

**Task identifier:** PF-006A. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage B (directly after the 013E checkpoint). **Size:** S (estimate). **Audit recommendations:** R-19 (part); owner requirement 1. **Decisions:** ADR 0057 (direction approved; formal acceptance at 013E), ADR 0052 (accepted).

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Bring forward from PF-011 the small part of the execution-target work that the native frontend's workspace service boundary (NF-008) builds on, so that there is one set of target, identity and disconnection contracts and no duplicate abstraction. It also makes the reconciliation of ADR 0044 and ADR 0057 testable: pending local edits stay responsive and authoritative whatever the workspace services are doing.

## Prerequisites

- PF-002 (types), PF-004 (invalidations) and PF-006 (subsystem lifecycle) complete.
- The direction of ADR 0057 is approved; this package implements only what that direction and ADR 0044 already agree on. If the 013E checkpoint changes ADR 0057, this file is corrected first.
- Shapes confirmed with the native frontend queue (NF-008) before coding.

## Scope and affected components

- `crates/ide-contracts` (`ExecutionTarget`, `ResourceId`, `Place`, `DocumentId`, `ContractError::Disconnected` and `Interrupted`, `Invalidation::Target` and `Resync`: defined in PF-002, exercised here).
- `crates/ide-core`: documents, save path, tickets and epochs, subsystem `workspace_changed` and resynchronisation; a test-support module.
- Docs: remote.md, interfaces.md.
- No frontend code. NF-008 consumes the result.

## Architectural changes

- A session records, per target, a connection state and an epoch. `Local` is always connected.
- On disconnection: `Invalidation::Target`; workspace service calls for that target return `Disconnected`; running operations report `Interrupted` and are not replayed unless idempotent by transaction id.
- On reconnection: the epoch advances, results from the old epoch are dropped, and each subsystem emits exactly one `Resync`.
- **Pending local edits are authoritative and immediately responsive.** Editing an open document never consults a workspace service. A disconnected document stays open and editable with its unsaved text intact; saving returns a typed error until the target is back.
- A test-only target wraps the local workspace services with injected latency, dropped replies and forced disconnection. It is compiled only for tests and is the single synthetic target used by both queues.

## Implementation requirements

- Implement the per-target state, the typed errors on the workspace service entry points, and resynchronisation through the `Subsystem` lifecycle from PF-006.
- Implement the test target in a test-support module that the native frontend's tests can depend on.
- List in the ledger every workspace service entry point and whether it already has an asynchronous form; add none that is synchronous.
- Do not thread targets through process launch specifications or service keys here: that is PF-011.

## Migration and compatibility

- No behaviour change for local workspaces; existing suites are the oracle.
- NF-008's local stand-in, if one was written, is removed in favour of this package and the removal is recorded in both ledgers.
- Remote persistence, semantic synchronisation, conflict resolution and broader document authority are untouched and remain with P4-039.

## Security and performance requirements

- A workspace file can never select or add a target.
- Under injected latency the editing workloads hold budget B-1: the local editor never waits on a workspace service (invariant I-1).
- Epoch and state checks are constant time; nothing is added to the typing path.
- Unsaved text is never discarded by disconnection, reconnection or resynchronisation.

## Required tests and benchmarks

- Latency, dropped reply, disconnect and reconnect cases; exactly one `Resync` per subsystem; stale results dropped.
- Editing while disconnected: edits, undo and redo work; unsaved text preserved across reconnect; save refused with the typed error, then succeeds after reconnection without losing edits made meanwhile.
- Keystroke workload under 200 ms injected service latency, compared with the baseline.

## Acceptance criteria

- The test target exists and is usable from the native frontend's tests.
- The cases above pass in the fast or integration tier.
- remote.md and interfaces.md mark what is Existing.
- NF-008 depends on this package and defines no target, identity or error type of its own.

## Explicit non-goals

- No remote transport, agent, WSL, SSH or container support; no transport may be selected without separate approval.
- No decision on remote persistence, synchronisation, conflict resolution or document authority (P4-039).
- No supervised-service or launch-specification changes (PF-011).

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: architecture, rust-engineering, concurrency-testing, platform-contracts.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-006A to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(006A): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
