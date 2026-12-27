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

## Design to be tested (2026-12-27, nothing of it is built or shown yet)

1. **An output folder of the agent's own**, private to Sorite, for each project and approved plan. The person's `target/` is neither used nor written. The program the agent debugs is the one there, so the approved configuration needs a rule for the other path.
2. **A sealed record of that folder.** After a build Sorite lists every file the next build could use: compiled build scripts, libraries, macros, what scripts wrote, Cargo's own notes. Before the next one it compares. Anything changed, missing or new: the folder is emptied and everything is built again. To measure: digests of all of it, against device, file number, size and change time, which a program without administrator rights cannot set on Linux; on Windows it can, so digests there.
3. **Looked at again after the build**, because another program can write while it runs. A difference makes the result *not known*.
4. **Libraries a script links:** Cargo names the folders and libraries (`build-script-executed`: `linked_paths`, `linked_libs`). Those in the project are inputs like sources. One that cannot be found or changed makes the program *not known* or is built again.
5. **Scripts at worked-out paths:** when a build script or macro starts or reads something whose name the source does not spell out, every file of the project that is not an ordinary source is part of the plan. It asks more often, and nothing changes unseen.
6. **Freshness by content:** Cargo goes by times. A source whose content differs from the last build while Cargo finds nothing to do is built again.
   Seen while building Sorite itself (2026-12-27): two checkouts of one repository shared an output folder, and Cargo took a library built from the older one for the current one. That time the build failed. With the same interfaces it would have passed with the other checkout's code. A folder therefore belongs to one project at one place.
7. What stays open and has to be said: a program with the person's rights that writes between the last look and the start, the system's own programs and libraries, Cargo's download cache.
