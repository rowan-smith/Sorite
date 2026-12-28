# AG-020 — An agent rebuilds an approved program (Rust first, test builds only)

**Task identifier:** AG-020. **Queue:** agentic operation. **Priority:** P1. **Checkpoint: stop for the owner before activation in product builds.**

## Objective

Build what [ADR 0118](/docs/docs/adr/0118-agent-builds-of-an-approved-program.md) describes, accepted by the owner on 2026-12-26 (/docs/docs/roadmap/agentic-operation-validation.md#ag-020-owner).

## Scope

- Sections 1 to 8 of the ADR for Cargo. No other provider.
- Security amendments 8 to 14 of ADR 0076, for agent test runs as well (10 and 11).
- Five builds for each approval by default, one agent build at a time over all sessions.

## Requirements of the owner

- Build scripts, procedural macros, compiler wrappers, local dependencies and generated code are treated as code that can run.
- The plan's fingerprint covers the identity of the executables, the configuration that applies, the build definitions of local dependencies too, and changes to executable inputs of the build.
- The race between checking a plan and starting its process is addressed.
- Cargo's offline resolution is told apart from real network isolation, in the interface and the documents.
- An outdated or unverifiable program never counts as verification of a reviewed fix.
- The existing supervisor, task runner, evidence records and waiting are reused.
- Tests with real Cargo workspaces: build scripts, procedural macros, local dependencies, changed build definitions, interrupted builds.

## Boundaries

- No shell, no arbitrary task, no automatic installation of dependencies, no standing permission.
- The class exists in test builds only, until the mandatory tests 19 to 30, an independent review and a separate decision of the owner.

## Completion

- Ledger section #ag-020 with a trace of each requirement, commit `agentic(AG-020): …`, a decision card about activation. This file stays until that decision.

## State

Built on 2026-12-26 for test builds and reviewed independently. **On 2026-12-27 the owner kept it out of product builds.** What is left is the revised design:

## Remaining work

Binding: /docs/docs/roadmap/agentic-operation-validation.md#ag-020-activation.

1. Reproduce each failure with a real Cargo workspace first: an exchanged compiled build script, an exchanged library or macro, a script started by a worked-out path, a linked library of the project that changed.
2. Compare designs against them: output folders of the agent's own with a bound, a record of the digests of what Sorite's own builds made, a clean build. State which failure each one stops and which it does not.
3. Measure storage, compile time, memory and cleaning up on real workspaces.
4. Build again, or say "not known", whenever an input or a result cannot be established. Never "verified and current" then.
5. Keep apart: approved plan, origin of results, successful compilation, a reviewed change in the program.
6. Apply what matters to agent test runs, which product builds have.
7. An amendment to ADR 0118, an independent review, and a decision card. No activation before.

## Design (tried on 2026-12-28)

[ADR 0118, every build starts from nothing](/docs/docs/adr/0118-agent-builds-of-an-approved-program.md#reuse): seven failures reproduced with `experiments/agent-builds/try.py`, the design stops all of them, costs measured. Built the same day for test builds: `crates/ide-core/src/build_outputs.rs`, contract 3.54, the start of the built program, a test for each failure ([ledger](/docs/docs/roadmap/agentic-operation-validation.md#ag-020-reuse)).

The independent review of 2026-12-28 found 14 points, five of them serious; the corrected design is in the same places ([ledger](/docs/docs/roadmap/agentic-operation-validation.md#ag-020-reuse-review)).

Left:

1. The new tests on Windows (extended run).
2. A fifth independent review, of what changed after the fourth: that one found eight points around what a result says and what can hand back earlier results ([ledger](/docs/docs/roadmap/agentic-operation-validation.md#ag-020-reuse-review-4)).
3. The card: turn it on or not; whether agent **test runs**, which product builds have, are built from nothing too, at the price of a full build for each run.
