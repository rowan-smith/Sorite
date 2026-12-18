# 0054: Subsystems own their state inside ide-core

- Status: Accepted by the owner on 2026-12-10, subject to the clarifications recorded at the end of this record
- Date: 2026-12-09
- Builds on [0001](./0001-rust-workspace-boundaries.md) and [0033](./0033-capability-and-command-contracts.md); audit findings A-2, A-8; specification: [crate architecture](../architecture/platform/crates.md#core-subsystem-ownership)

## Context

`Ide` has about 70 fields and roughly 390 public methods in 27 `impl` blocks. Feature files are child modules of `session.rs` through `#[path]`, so each can reach every field. There is no boundary inside the core to confine a contribution, a review or a test to. About 70 more packages are queued to add to it.

## Decision

- `Ide` becomes a **composition root** holding a small **kernel** (documents, roots, trust, settings, background pools, waker, clock), the **platform** (registries, invalidations, access check) and **subsystems**.
- A subsystem is a struct that owns its fields privately, exposes typed methods and receives a **narrow context** borrowing only kernel parts and the event sink. It cannot reach another subsystem's fields; where two must cooperate the root passes a value or a narrow trait.
- A four-method **lifecycle trait** (`poll`, `permission_changed`, `roots_changed`, `shutdown`) covers what the root must do to every subsystem.
- Workers start on first use. One-shot threads move to bounded pools.
- **No crate split.** A subsystem becomes a crate only when a dependency reason appears.
- New subsystems follow the rule at once; existing ones move when next changed, behaviour unchanged. No new `#[path]` child modules of `session.rs`.

## Alternatives considered

- **Split `ide-core` into a crate per subsystem.** The subsystems share documents, trust and pools; the result would be many crates passing a mutable context around, and slower builds.
- **Leave it.** No cost now; no internal boundary ever.
- **A generic subsystem registry looked up by name.** A service locator by another name.

## Consequences

- Reviews and tests can be scoped to a subsystem.
- Trust revocation and shutdown cannot skip a subsystem.
- A later crate extraction is a move, not a redesign.
- `impl Ide` forwarding methods remain during migration and are deprecated in groups.

## Validation

Package PF-006: the context and trait exist, three subsystems are migrated with unchanged tests, a test asserts no thread is started before first use, and the version control threads run on a bounded pool.

## Owner clarifications (2026-12-10)

The owner accepted this record with the following requirements. They are part of the decision.

- The Phase 3 queue owner executes the Phase 3A packages and owns every change to `ide-core` and the shared crates below it.
- This work is separate from the investigation into language-service memory, persistent semantic intelligence, indexing, background resource coordination and allocation efficiency. Subsystem ownership does not supersede, pre-empt or stand in for that investigation, and makes no claim about its outcomes.

## Implementation note (PF-006, 2026-12-10)

Built as decided: `ide_core::subsystem` (`Cx`, `Subsystem` with `poll`, `permission_changed`, `roots_changed`, `shutdown`), `ide_core::pool` for version control, terminals, tasks and version control migrated, Git looked for on first use. `permission_changed` takes no root, because the trust store does not report which folder changed; subsystems re-check their work. Details and what stays on `impl Ide`: [crate architecture](../architecture/platform/crates.md#as-built-pf-006).

## Stage B checkpoint (2026-12-11)

The owner accepted the architecture as delivered in Phase 3A Stage B (see the [Phase 3A validation ledger](../roadmap/phase-3a-validation.md)).
