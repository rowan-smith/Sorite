# AW-003 — Subject contexts, view badges and structured progress

**Task identifier:** AW-003. **Queue:** unified agentic workbench. **Priority:** P2.

## Objective

Add the remaining generic mechanisms of ADR 0080 (decisions 4 to 6) with non-AI consumers.

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-workbench.md. Specification: /docs/docs/architecture/platform/agentic-workbench.md. Assessment: /docs/docs/roadmap/agentic-workbench-assessment.md. ADRs 0080, 0081, 0082 (accepted in principle 2026-12-12; formal acceptance at AW-010). Owner decision: /docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12 (D1 to D11 as recommended, D5 conversations persisted by default). Builds on the approved agentic operation plan (ADRs 0076, 0077; /next-impl/agentic/), ADRs 0044, 0051 to 0056, 0058, 0071, 0072, 0074, 0078 and the unified UI rules (/docs/docs/roadmap/unified-ui.md#rules).

## Dependencies and prerequisites

- AW-002; UI-006 notification service.

## Existing implementation to inspect or reuse

- Command registry and contexts (existing)
- Menus model (existing)
- Core notifications and `NotificationProgress` (existing)

## Functional requirements

- Subject contexts `Symbol`, `Diagnostic`, `Test`, `Change`, `StackFrame`, `Reference` with core-resolved subject ids and named menu locations.
- View badge source: a registered capability query returning count and level, refreshed on invalidation.
- Optional bounded step list on progress records (at most 32 steps; pending, running, done, failed, skipped), drawn by the notification centre and any view.
- Adopt at least one non-AI consumer of each: a test context action, a Problems badge, a task with steps.

## Architectural and integration requirements

- One command path; subjects never come from request data.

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

- Forged subject id tests; reserved badge level refusal; step list bounds; UI tests for badge and steps in both themes.

## Measurable acceptance criteria

- Each mechanism has a non-AI consumer in the product and tests.

## Required documentation and ADR updates

- ADR 0080 notes; commands and notifications docs.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named here: rust-engineering, ai-integration, security, testing.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the CI strategy selects for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/agentic-workbench-validation.md (created by AW-001).
- Commit as `workbench(AW-003): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.
