# AW-004 — Sorite AI contributions and lazy activation (before EM-011)

**Task identifier:** AW-004. **Queue:** unified agentic workbench. **Priority:** P1.

## Objective

Register the Sessions view, Agents view, conversation tab type, AI commands, context actions, settings and status item as first-party contributions owned by the AI host, active only when AI is enabled, with ids that `sorite.ai` keeps at EM-011 (ADR 0082).

## Relevant architectural context

Plan: /docs/docs/roadmap/agentic-workbench.md. Specification: /docs/docs/architecture/platform/agentic-workbench.md. Assessment: /docs/docs/roadmap/agentic-workbench-assessment.md. ADRs 0080, 0081, 0082 (accepted in principle 2026-12-12; formal acceptance at AW-010). Owner decision: /docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12 (D1 to D11 as recommended, D5 conversations persisted by default). Builds on the approved agentic operation plan (ADRs 0076, 0077; /next-impl/agentic/), ADRs 0044, 0051 to 0056, 0058, 0071, 0072, 0074, 0078 and the unified UI rules (/docs/docs/roadmap/unified-ui.md#rules).

## Dependencies and prerequisites

- AW-002, AW-003.

## Existing implementation to inspect or reuse

- AI host registration paths (existing)
- ADR 0074 settings model (existing)
- Reserved status ids (existing)

## Functional requirements

- Contribution set with stable ids `sorite.ai.sessions`, `sorite.ai.agents`, `sorite.ai.conversation`, `sorite.ai.*` commands.
- Lazy activation on first AI command, view or tab; restoration placeholders do not activate.
- AI disabled: nothing registered, no store, no thread, no timer.

## Architectural and integration requirements

- Contributions registered by the AI host; no AI-specific code in the shell beyond renderers selected by id.

## Performance and resource requirements

- Activation latency of the first AI command recorded.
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

- AI-disabled tests (registry, threads, files); lazy activation tests; restoration does not activate.

## Measurable acceptance criteria

- With AI disabled, the registry, thread list and open files are identical to a build without AI.

## Required documentation and ADR updates

- AI guide; settings reference.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, this queue's README and this file. Load only the skills named here: rust-engineering, ai-integration, security, testing.
- Inspect the code named above before writing; names here are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the CI strategy selects for every affected crate, plus the docs build. Report exact commands and real outcomes; disclose anything not run.
- Append a section for this package to /docs/docs/roadmap/agentic-workbench-validation.md (created by AW-001).
- Commit as `workbench(AW-004): …` and delete this file and its README line in the same commit. A blocked package keeps its file with a blocker note.
