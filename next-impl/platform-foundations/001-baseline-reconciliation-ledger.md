# PF-001: Baseline, reconciliation and ledger

**Task identifier:** PF-001. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage A (before Phase 3 013D). **Size:** S (estimate). **Audit recommendations:** R-24, R-26. **Decisions:** none (prepares evidence for all).

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Give Phase 3A a measured starting point and a place to record evidence, and correct the documentation the audit found stale, before any code changes. Every later package compares against this baseline; without it the budgets in /docs/docs/architecture/platform/performance-budgets.md are unverifiable.

## Prerequisites

- The current Phase 3 package has reached a safe integration point: committed, pushed, tests passing, nothing half-migrated. Record the exact commit used as the baseline.
- Phase 3A is approved (2026-12-10).

## Scope and affected components

- New: /docs/docs/roadmap/phase-3a-validation.md (ledger).
- Read and measured, not changed: the root workspace, `apps/desktop-web/src-tauri`, `apps/desktop-web/session-host`, `tools/perf`, the WebView workloads under `apps/desktop-web/src/perf/`.
- Documentation only: /docs/docs/architecture/components.md and /docs/docs/architecture/overview.md (crate list and dependency directions), /docs/docs/roadmap/phase-3a.md (status).
- No product code.

## Architectural changes

None. This package records the current architecture as the baseline: crate list, dependency edges (`cargo metadata`), line counts per crate and per `ide-core` module, the number of public methods on `Ide`, the number of bridge commands, and the count of fingerprint reporters in the session host.

## Implementation requirements

- Create the ledger with: sources and commits; the entry format (changed files, decisions, requirement-to-evidence trace, measurements, limitations); and measurement fields for layer (frontend, core document, platform, language services, complete workspace), machine, operating system, display resolution, scale factor, refresh rate, renderer, and whether the display was virtual.
- Record structural counts with the commands used, so later packages can re-run them.
- Run the existing drivers unchanged and record results with variance over at least five runs: core keystroke at 100 KB and 900 KB, session creation and opening the 500-file sample, whole-tree idle memory, idle CPU, the bridge workloads, and a workload with 100 open documents with diagnostics. If a workload named here does not exist, say so and add only the smallest driver needed in `tools/perf`.
- Record clean and incremental build times (`cargo build --timings`, one-line edit in `ide-text`, `ide-core` and one language module) for the root workspace and both WebView workspaces.
- Reconcile the package list in phase-3a.md with the Phase 3, native frontend, Phase 4, 4H and 5 queues as they are on that day; list every difference from the plan as written.
- Correct the stale component documentation the audit names (finding A-8, R-26): crate list, dependency rule, and the names `axiom` and `sorite` as they exist today. Do not rename anything.

## Migration and compatibility

- No behaviour changes. The only new code permitted is a missing measurement driver in `tools/perf`.
- If the Phase 3 head has moved since `60f625a`, state what changed and whether any PF package needs amending; do not amend other packages silently.

## Security and performance requirements

- Measurements are taken on a quiet machine, labelled CI runner, virtual machine or physical hardware, and never compared across classes.
- Physical hardware being unavailable does not block this package (owner decision): add a pending-verification row for each number that needs it, stating what was measured instead and where. Never report a number that was not taken.
- No measurement becomes a CI gate.
- No secrets or user paths in recorded output.

## Required tests and benchmarks

- The commands for every recorded number are in the ledger and can be re-run.
- `cargo test --workspace --locked` passes at the baseline commit, recorded with counts, so later regressions are attributable.
- Docs build passes.

## Acceptance criteria

- The ledger exists, is linked from phase-3a.md and the sidebar, and contains the baseline for budgets B-1 to B-9 with variance, or an explicit statement for each number that could not be taken and why.
- The structural counts are recorded.
- Component documentation matches the repository.
- Differences between the plan and the repository are listed for the owner.

## Explicit non-goals

- No product code, no renames, no new crate.
- No budget is confirmed or changed here: B-2 to B-4 stay provisional until the owner has read the baseline.
- This baseline serves the platform foundations only. It does not replace or pre-empt the separate investigation into language-service memory, persistent semantic intelligence, indexing, background resource coordination and allocation efficiency; record language-service figures per process without drawing conclusions for that investigation.
- No physical-hardware claims unless physical hardware was used.

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: architecture, performance, documentation.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-001 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(001): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
