# EM-013 — Checkpoint B: first-party modularity and the disable contract

**Task identifier:** EM-013. **Queue:** extension management, Stage B. **Priority:** P1. **Checkpoint: stop for owner review.**

## Objective

Review Stage B before diagnostics and before P4-035 builds on it.

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) and 0073 (accepted with clarifications). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- EM-007 to EM-012.

## Existing implementation to inspect or reuse

- The ledger and the checkpoint protocol

## Functional requirements

- Extended CI on three operating systems; memory and start-up against the baseline with each bundled extension disabled; security review of scopes and disable.
- All owner amendment 5 measurements repeated against the EM-001 baseline; improvements reported only where measured.

## Architectural and integration requirements

- Unified UI rules apply.
- Reuse the one registry, manifest model, contribution contracts and lifecycle; no second extension manager.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden; no new start-up work.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Trust, provenance and grants are derived by the Rust host, never from self-declared manifest data or a frontend.
- Workspace trust and per-root permissions are unchanged; disabling never revokes grants or deletes configuration.
- No extension code runs (ADR 0055); untrusted manifest input is size-, depth- and count-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim a platform that was not exercised. Missing hardware adds a pending verification row and does not block.

## Exclusions and scope boundaries

- No executable extension runtime; no marketplace, signing, registry or remote catalogue; no new process boundary.

## Required automated and manual tests

- Full applicable CI and extended tier.

## Measurable acceptance criteria

- Owner approves Stage B; open findings listed.

## Required documentation and ADR updates

- Ledger checkpoint section; P4-035 amendment confirmed.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named: extensions-and-theming, security, plus testing skills as needed.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality.
- Run the checks in the queue README for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/extension-management-validation.md (created by EM-001).
- Commit as `em(013): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment 2026-12-11: owner clarifications (ADR 0073 accepted)

- Re-run the real-Git disable regression test (EM-009) and the rainbow extension measurements (neither, either, both enabled) against the baseline.
