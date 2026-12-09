# PF-004: Typed invalidation events from the core

**Task identifier:** PF-004. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage B (directly after the 013E checkpoint). **Size:** M (estimate). **Audit recommendations:** R-02. **Decisions:** ADR 0052 (accepted with clarifications).

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Make the core say what changed. Today `ide-core` emits a single `IdeEvent::Changed` and the session host derives about 25 typed events by fingerprinting state after every job (audit A-7, D-2, P-2). No other consumer can observe changes, each new subsystem adds a fingerprint, and the cost grows with open documents. The native workbench model (NF-007), extensions and AI context all need the same events.

## Prerequisites

- PF-002 complete (the `Invalidation` type).
- Phase 3 013E checkpoint passed.

## Scope and affected components

- `crates/ide-core/src/session.rs` (`IdeEvent`, existing, around line 167), every subsystem module that mutates observable state, `crates/ide-core/src/tickets.rs`.
- `apps/desktop-web/session-host/src/owner.rs` and the reporters in `navigation.rs`, `semantics.rs`, `search.rs`, `tasks.rs`, `diagnostics.rs`, `debug.rs` (fingerprinting, existing).
- `apps/desktop` (egui) event handling.
- Docs: shared-contracts.md, desktop-web architecture page.

## Architectural changes

- The core owns a bounded, coalescing set of pending `Invalidation` values per session. Subsystems mark an invalidation at the point of mutation. Consumers drain the set after an owner turn.
- Invalidations carry identity (document id, root id, terminal id) and never content. Consumers pull state with existing queries.
- `IdeEvent::Changed` remains for the egui frontend until it is converted or retired; it is derived from a non-empty set.
- The session host maps `Invalidation` to its existing wire `Event` values one to one where they exist, and deletes the matching fingerprint.

## Implementation requirements

- Add `Ide::mark(Invalidation)` (internal) and `Ide::take_invalidations() -> impl Iterator` (public), with a fixed capacity and coalescing rules documented per variant: identical values merge; `Document` keeps the latest revision; overflow collapses to a per-area value, never drops silently.
- Convert subsystems in this order, each in its own commit with the bridge tests as the safety net: tasks, terminals, AI (they already keep version counters), then version control, debug, search, history, diagnostics and semantics, explorer and roots.
- A subsystem is converted when its fingerprint reporter is deleted and its bridge tests pass unchanged.
- Any fingerprint that cannot be removed in this package is listed in the ledger with the reason and the package that will remove it.
- Rule recorded in AGENTS-level documentation: a new subsystem emits invalidations and never adds a fingerprint.
- Delivery stays within the existing cap of 64 events per owner turn (existing bound).
- Overflow is reliable (ADR 0052 clarification): when a consumer's pending set overflows, its entries for an area collapse into one `Resync`; the consumer's next pull returns current state with its revision. A test proves that after any overflow a consumer that pulls on `Resync` ends in the same state as one that saw every event.
- Every pull names or returns the revision, epoch or generation it reflects; consumers discard older results.

## Migration and compatibility

- Wire `Event` names and payloads do not change; the WebView page needs no change.
- egui behaviour unchanged.
- Conversions are incremental: at every commit both mechanisms may coexist for different subsystems, never for the same one.
- NF-007 consumes `take_invalidations` directly; if it already built an adapter, this package names it for removal.

## Security and performance requirements

- Marking is O(1) and allocation-free in the common case; nothing is computed on the typing path beyond setting a flag for the edited document (invariants I-1, I-2).
- The set is bounded; a storm cannot grow memory.
- Events carry no content, so an observer without read permission learns only that something changed; whether even that is visible to a caller is decided by the access class in PF-005.
- Budget B-5: owner-thread work per job is lower than the baseline and independent of the number of open documents. Budget B-1 holds.

## Required tests and benchmarks

- Unit tests for coalescing and overflow.
- For each converted subsystem: a test that a mutation yields exactly the expected invalidation and that no mutation is missed (property test over operation sequences comparing against the old fingerprint result while both exist).
- Existing session-host bridge tests pass unchanged.
- Storm test: 10,000 marks in one turn stay within bounds.
- Benchmarks: bridge workloads and the 100-open-documents workload before and after; keystroke workloads.

## Acceptance criteria

- All listed subsystems emit invalidations; their fingerprint reporters are deleted, or the remainder is listed with reasons.
- No wire change; all existing tests pass on Linux, and the extended tier passes on macOS and Windows.
- B-1 and B-5 results are recorded with variance.
- The rule for new subsystems is documented.

## Explicit non-goals

- No general event bus, no subscriptions by string topic, no payload-carrying events.
- No delivery to extensions or AI yet (PF-009, PF-015).
- No change to the replica protocol.

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: architecture, rust-engineering, performance, concurrency-testing.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-004 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(004): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
