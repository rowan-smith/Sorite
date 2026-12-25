# AW-013 — Performance and resource validation

**Task identifier:** AW-013. **Queue:** unified agentic workbench. **Priority:** P1.

## Objective

Measure the assessment's scenarios across the whole process tree and fix regressions found (assessment section 5).

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-workbench.md. Specification: /docs/docs/architecture/platform/agentic-workbench.md. Assessment: /docs/docs/roadmap/agentic-workbench-assessment.md. ADRs 0080, 0081, 0082 (accepted by the owner at AW-010, 2026-12-19). Owner decision: /docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12 (D1 to D11 as recommended, D5 conversations persisted by default). Builds on the approved agentic operation plan (ADRs 0076, 0077; /next-impl/agentic/), ADRs 0044, 0051 to 0056, 0058, 0071, 0072, 0074, 0078 and the unified UI rules (/docs/docs/roadmap/unified-ui.md#rules).

## Dependencies and prerequisites

- AW-011, AW-012; EM-011 (sorite.ai packaging).

## Existing implementation to inspect or reuse

- PF-016 harness; Phase 4H methodology if available

## Functional requirements

- All scenarios of assessment section 5 recorded with conditions.
- Disabled-is-dead and enable/disable cycle results.
- Fixes for regressions found, each with a regression test.
- Owner condition at AW-010 (2026-12-19): measure conversation persistence (write and load cost, file sizes at the bounds), owner-thread latency while runs and persistence are active, streaming overhead, and resource reclamation after runs end and after Sorite AI is turned off. Fix any significant interaction latency caused by synchronous persistence (move the write off the owner thread or bound it), with a regression test.

## Architectural and integration requirements

- Advisory numbers only.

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

- Benchmarks as examples or ignored tests; resource-safety tests (bounds, cancellation, leaks) as normal tests.

## Measurable acceptance criteria

- No residual thread, handle or process after disable; zero network on restore.

## Required documentation and ADR updates

- Ledger; Phase 4H input notes.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named here: rust-engineering, testing, performance.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the CI strategy selects for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/agentic-workbench-validation.md (created by AW-001).
- Commit as `workbench(AW-013): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.

## Amendment 2026-12-24: external-agent MCP dogfooding pilot

For the optional P4-034A development adapter, measure complete process-tree overhead, queue and owner latency, no extra semantic services, disconnect/drain and no cost when disabled. Keep production external protocols excluded from AW-013; this is a measurement of a separately scoped pilot, not broader adapter approval.

## Amendment 2026-12-25: agent, skill and capability management

Depends on P4-035A as delivered or explicitly owner-deferred. Measure metadata-first discovery, first management view/preview and filtering, hidden/closed/disabled idle, repeated open/close and enable/disable, large catalogue bounds, context budget, owner-thread latency and full process-tree memory. Confirm no new startup scans, processes, network or polling and no implicit run stop/start. Use the canonical management spec, existing harness and advisory performance policy.
