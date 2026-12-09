# PF-006: Subsystem ownership and lifecycle inside the core

**Task identifier:** PF-006. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage B (directly after the 013E checkpoint). **Size:** L (estimate). **Audit recommendations:** R-13, R-16, R-23. **Decisions:** ADR 0054 (accepted with clarifications).

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Stop the session type from growing. `Ide` has about 70 fields and 390 public methods across 27 implementation blocks, and every feature adds more (audit A-1, A-2). The fix is ownership, not more crates: each subsystem owns its state behind a small interface and the session composes them. This also gives lifecycle hooks one shape, moves version-control threads to a bounded pool, and defers work that today starts eagerly.

## Prerequisites

- PF-004 and PF-005 complete.

## Scope and affected components

- `crates/ide-core/src/session.rs`, `lib.rs`, `background.rs`, and three subsystems chosen for the first migration: `tasks.rs`, `terminals.rs`, `vcs*.rs`.
- `crates/ide-core/src/tool_discovery.rs` (existing example of the snapshot pattern).
- Docs: crates.md, /docs/docs/architecture/overview.md.

## Architectural changes

- Three layers inside `ide-core`, as modules, not crates: kernel (documents, transactions, roots, trust, tickets, owner loop), platform (registries, access, invalidations, proposals), subsystems.
- A subsystem is a struct that owns its fields and exposes its operations as its own methods. It receives a narrow context `Cx` giving access to kernel services it is allowed to use (documents by id, access check, mark invalidation, spawn on the bounded pool, tickets). It never receives `&mut Ide`.
- A four-method `Subsystem` trait for lifecycle only: `poll`, `workspace_changed`, `suspend`, `shutdown`. Feature operations are not on the trait.
- Subsystems do not call each other directly; cross-subsystem effects go through the kernel (a proposal, an invalidation, or a query on the capability registry once PF-009 exists).
- One bounded worker pool with named lanes replaces per-feature thread spawning for version control (R-16).

## Implementation requirements

- Define `Cx`, the trait and the pool. Keep them minimal; add nothing that a migrated subsystem does not use.
- Migrate tasks, terminals and version control. For each: move fields off `Ide` into the subsystem struct, keep the public `Ide` methods as thin delegations so callers and tests are unchanged, and delete nothing public in this package.
- Version-control work runs on the bounded pool with a documented lane limit and queue bound; overload behaviour is to coalesce refreshes, never to block the owner thread.
- Defer eager work found by the audit (R-23): workers and the Git executable lookup start on first use, not at session creation.
- Add a test that fails when a new field is added to `Ide` outside an allow-list, and one that fails when a subsystem module imports another subsystem module.
- Record the rule: a new feature is a subsystem; a subsystem being changed materially is migrated in that change; P4-040 finishes the rest.

## Migration and compatibility

- Public `Ide` API unchanged; both frontends compile without edits.
- Each subsystem migrates in its own commit and can be reverted alone.
- Remaining subsystems are untouched and listed in the ledger with the package expected to migrate them.

## Security and performance requirements

- Owner-thread behaviour is unchanged; no lock is added around the session.
- Pool lanes are bounded; background callers cannot starve user input (invariant I-10).
- Budgets B-1, B-2 and B-3 hold. Deferred start-up work should reduce session creation time; record it, do not claim it in advance.

## Required tests and benchmarks

- All existing tests for the three subsystems pass unchanged.
- Concurrency tests: cancellation during shutdown, workspace change during a running version-control job, pool saturation with user jobs served first.
- Structure tests: field allow-list, no cross-subsystem imports.
- Benchmarks: session creation, idle memory, keystroke.

## Acceptance criteria

- Three subsystems own their state; `Ide` has fewer fields than the baseline count recorded in PF-001, and the count is recorded.
- Version control uses the bounded pool; no unbounded thread creation remains in it.
- Structure tests are in the fast tier.
- Budgets recorded; extended tier passes on three operating systems.

## Explicit non-goals

- No new crates. No split of `ide-core`.
- No dependency injection, service locator or dynamic lookup of subsystems.
- No migration of subsystems beyond the three, unless trivial.
- No work on language-service memory, persistent semantic intelligence, indexing, background resource coordination across the product, or allocation efficiency: that is a separate investigation which this package does not supersede. The bounded pool here serves the migrated subsystems only.
- No async runtime.

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: architecture, rust-engineering, concurrency-testing, performance.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-006 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(006): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
