# AW-014 — Final checkpoint

**Task identifier:** AW-014. **Queue:** unified agentic workbench. **Priority:** P1. **Checkpoint: STOP for the owner.**

## Objective

Owner acceptance of the unified agentic workbench before P4-040.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-workbench.md. Specification: /docs/docs/architecture/platform/agentic-workbench.md. Assessment: /docs/docs/roadmap/agentic-workbench-assessment.md. ADRs 0080, 0081, 0082 (accepted by the owner at AW-010, 2026-12-19). Owner decision: /docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12 (D1 to D11 as recommended, D5 conversations persisted by default). Builds on the approved agentic operation plan (ADRs 0076, 0077; /next-impl/agentic/), ADRs 0044, 0051 to 0056, 0058, 0071, 0072, 0074, 0078 and the unified UI rules (/docs/docs/roadmap/unified-ui.md#rules).

## Dependencies and prerequisites

- AW-013; AG-019.

## Existing implementation to inspect or reuse

- Ledger

## Functional requirements

- Summary of delivered behaviour, measurements, security tests, limitations and Phase 5 polish items.

## Architectural and integration requirements

- No new features.

## Performance and resource requirements

- No AI work on the UI thread or the session owner thread beyond bounded bookkeeping (F-2).
- Every queue, cache, history, job and buffer has a stated bound and overload behaviour.
- Nothing runs, polls or samples while the feature is unused, disabled or its view is hidden; no new start-up work.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Caller identity, agent session, generation and class are established by the host, never by request data, model output or view state.
- Conversation persistence grants no authority; every bounded execution follows the charter rules of ADR 0076.
- Approvals only in reserved first-party native chrome; the AI debugger-control exclusion stays until AG-006 and agentic debugging in normal sessions only after AG-012.
- Untrusted input (model output, tool output, stored conversation files, contributed descriptors) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64. Record which evidence comes from CI runners, virtual machines or physical machines; never claim an unexercised platform. Missing hardware adds a pending verification row and does not block.

## Exclusions and scope boundaries

- No separate application modes, no AI-specific docking, tab or layout infrastructure, no second agent subsystem.
- No executable extension runtime, no external agent protocol, no remote targets, no change to accepted access policies.
- No change to the frozen WebView workbench; no merge to main, force-push, release or signing.

## Required automated and manual tests

- Extended CI green on three operating systems.

## Measurable acceptance criteria

- Owner's decision recorded; remaining items moved to Phase 4H or Phase 5 explicitly.

## Required documentation and ADR updates

- Plan status; ADR statuses.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named here: rust-engineering, ai-integration, security, testing.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the CI strategy selects for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/agentic-workbench-validation.md (created by AW-001).
- Commit as `workbench(AW-014): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment 2026-12-25: agent, skill and capability management

Trace P4-035A management views (definitions vs runs, scoped skill/instruction selection and provenance, exact capability/connection projections, unknown/conditional authority, lazy lifecycle and security) to delivered tests, user documentation/screenshots and AW-013 measurements or explicit owner deferral. Production MCP/inbound tools/executable runtime remain separate gates.

Carried from P4-035A: files chosen on **Agents & Skills** go to conversations and edit requests only. Ask the owner whether agent runs should get them, and how the person sees them first, since a run's requests have no preview; and whether files of personal folders may ever be sent.
