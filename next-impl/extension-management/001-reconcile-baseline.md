# EM-001 — Reconcile the plan with the repository and record a baseline

**Task identifier:** EM-001. **Queue:** extension management, Stage A. **Priority:** P1.

## Objective

Confirm the audit against the current head and record what later packages are measured against.

## Relevant architectural context

Plan and audit: /docs/docs/roadmap/extension-management.md (approved 2026-12-11 with amendments; section "Owner decision"). Specification: /docs/docs/architecture/platform/extension-management.md. ADRs 0070, 0071, 0072 (accepted with amendments, which bind this package) and 0073 (accepted with clarifications). Builds on ADRs 0005, 0033, 0051, 0054, 0055; coordinate with ADRs 0065 to 0069.

## Dependencies and prerequisites

- Owner approval of the plan and ADRs 0070 to 0072 (or the amended versions).

## Existing implementation to inspect or reuse

- crates/ide-extensions (existing)
- crates/ide-core/src/extension_host.rs, session.rs (`BUNDLED_EXTENSIONS`, `set_extension_enabled`, `rebuild_contributions`) (existing)
- crates/ide-languages/src/provider/bundled.rs, ide-vcs registry, ide-ai providers, tool_discovery.rs (existing)

## Functional requirements

- Re-run the participation and bypass inventory (plan sections 2 and 3) at the current head; update the plan where it is out of date.
- Verify whether toolchain probes of a disabled language extension still run; record the finding.
- Create the ledger /docs/docs/roadmap/extension-management-validation.md.
- Baseline (owner amendment 5), repeatable commands recorded: cold and warm start; total process-tree memory idle and with the corpus open; idle CPU; first-use activation latency (first file of each bundled language, first VCS action); Extensions view opening and filtering (current dialog); disabling a language extension and Git (current path); 100 enable and disable cycles; workspace switching. Linux first; macOS and Windows where available, labelled.

## Architectural and integration requirements

- Read-only except the ledger and plan corrections.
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

- None beyond existing suites; baseline commands recorded so they can be repeated.

## Measurable acceptance criteria

- Ledger has the inventory, the toolchain-probe finding and the baseline with environment.

## Required documentation and ADR updates

- Plan corrections, ledger.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named: extensions-and-theming, security, plus testing skills as needed.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality.
- Run the checks in the queue README for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/extension-management-validation.md (created by EM-001).
- Commit as `em(001): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.
