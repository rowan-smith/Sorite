# PF-016: Phase 3A checkpoint

**Task identifier:** PF-016. **Initiative:** Platform Foundations (provisionally Phase 3A). **Stage:** Stage C (before Phase 3 018). **Size:** S (estimate). **Audit recommendations:** all. **Decisions:** ADRs 0050 to 0058: statuses updated on the owner's decision.

**Status:** approved by the owner on 2026-12-10 as part of Phase 3A. Not started. Follows the sequential worker and checkpoint protocols in the queue README.

## Objective and rationale

Stop for the owner's review before Phase 3 018 builds on the foundations. Confirm the foundations did what the plan said, at the cost the plan allowed, and that nothing was weakened.

## Prerequisites

- PF-001 to PF-015 complete, or deleted (PF-014 without approval), or blocked with the blocker recorded.

## Scope and affected components

- The ledger, the platform architecture pages, ADRs 0050 to 0058, the traceability matrix in phase-3a.md, the Phase 3 and native frontend queue READMEs.
- No product code beyond fixes found by the review.

## Architectural changes

None. This package verifies and records.

## Implementation requirements

- Follow the checkpoint protocol in /next-impl/README.md.
- Re-run every baseline measurement from PF-001 on the same machine and compare by layer against budgets B-1 to B-9; report variance; explain every regression or record it as unexplained.
- Re-run the structural counts (fields and public methods on `Ide`, fingerprint reporters, fixed lists and `match` dispatch remaining) and compare.
- Verify each invariant I-1 to I-10 has a test that is in a CI tier and passes.
- Review the access model against the threats in security-model.md; run the bypass and hostile suites on three operating systems.
- Update the traceability matrix: each of the 34 recommendations marked done, moved, or still open, with evidence links.
- Update every architecture page so Existing, Accepted, Proposed and Unresolved are accurate.
- List the amendments still needed in later queues and the decisions the owner must take, including ADR statuses.
- List every pending-verification row (physical hardware, platforms) honestly; none blocks the checkpoint by itself.

## Migration and compatibility

- None.

## Security and performance requirements

- No critical correctness, security or data-loss finding is carried past the checkpoint.
- Measurements are labelled with layer, machine and display conditions; nothing is claimed for hardware that was not used.

## Required tests and benchmarks

- Full workspace, WebView and session-host suites; extended tier on Linux, macOS and Windows.
- All Phase 3A benchmarks, compared with the baseline.

## Acceptance criteria

- The ledger contains the checkpoint section with all items above.
- The owner has what is needed to accept or change each ADR and to release Phase 3 018 and the dependent native frontend packages.

## Explicit non-goals

- No new features, no continuation past the checkpoint without the owner's approval.
- No conclusions for the separate language-service memory, indexing and allocation-efficiency investigation.
- No merge to main, release, tag or signing.

## Completion and validation

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, and the pages of /docs/docs/architecture/platform/ and the ADRs this file names. Load only these skills: architecture, code-review, security, performance, documentation.
- Inspect the code named above before writing. Names in this file are proposals unless marked existing; the repository is the source of truth. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, for the WebView workbench and session host when touched, and the docs build. Report exact commands, tool versions, operating systems and real outcomes. Disclose anything not run. Never invent a measurement.
- Append a section for PF-016 to the ledger /docs/docs/roadmap/phase-3a-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment and layer, limitations and unverified behaviour.
- Commit as `pf(016): ...` and delete this file and its line in the queue README in the same commit. A blocked package keeps its file with a blocker note; stop dependent work and tell the owner.
