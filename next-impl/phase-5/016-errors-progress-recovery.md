# P5-016 — Errors, progress, cancellation and recovery workflows

**Task identifier:** P5-016. **Phase:** Phase 5 — UI, UX and daily-driver maturity. **Priority:** P1.

## Objective

Make failures understandable and recoverable, and make background work visible and cancellable.

## Relevant architectural context

Owner brief section 8.

## Dependencies and prerequisites

P5-002.

## Existing implementation to inspect or reuse

Notification, progress and error surfaces; recovery flows from P4-040.

## Functional requirements

- One notification model: transient, persistent and blocking, each with rules for when to use it.
- Error messages state what happened, why if known, and what to do, with the action attached.
- A background-tasks view listing running work with progress and cancel.
- Recovery workflows for crashed sessions, failed services, corrupt configuration and stores, and missing tools, each ending in a working state.
- Empty states that explain and offer the next step.

## Architectural and integration requirements

- Messages come from the core with stable ids; the frontend does not invent text for core errors.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No crash upload.

## Required automated and manual tests

- Each recovery workflow driven by fault injection.
- Message review against a checklist.

## Measurable acceptance criteria

- Every error id in the core has reviewed text and, where possible, an action.

## Required documentation and ADR updates

- getting-started/troubleshooting.md.

## Known risks and limitations

- Message volume; prioritise the frequent paths from dogfooding.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-5.md. Load only the skills named here: end-to-end-testing, documentation.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P5-016 to the ledger /docs/docs/roadmap/phase-5-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase5(016): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11. The rules for every package (unified-ui.md#rules) apply. Phase 5 is now the **polish phase** of the unified UI. The reference is /docs/docs/roadmap/unified-ui.md and the prototype, which replace the Architect values in this file (colours, sizes, rail contents, settings grouping); the frontend is the native workbench (ADR 0044), so WebView-specific wording here (React, CSS, Vitest, bundle size) reads as its native equivalent. Start from the inventory in unified-ui-validation.md: verify what earlier packages delivered, finish what is missing, polish, and never rebuild a complete area; if nothing remains, record the evidence and close. Delivered earlier: the notification service and centre, shared progress and shared loading, empty, error and unavailable states (UI-003, UI-006). Remaining here: review of every failure and long operation for clarity, cancellation and recovery.

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). Conversation and agent progress, failure and recovery messages follow the shared feedback patterns (step progress, notification centre).

## Amendment 2026-12-18: defects carried from Phase 3 (P4-001 triage)

The Version Control window's "Refreshing the status…" note moves the change list under the pointer; progress must not shift content.

## Amendment 2026-12-26: carried from AG-019 and AW-014 (owner)

Source: /docs/docs/roadmap/agentic-operation-validation.md#ag-019-owner, /docs/docs/roadmap/agentic-workbench-validation.md#aw-014-owner.

- Agent runs report step by step; show answers as they are written.
