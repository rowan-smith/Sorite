# P5-021 — Delegated agent runs

**Task identifier:** P5-021. **Phase:** Phase 5. **Priority:** P3. **Deferred requirement (owner, 2026-12-26). Needs a design and the owner's approval before any code.**

## Objective

One agent run may start one helper run, as approved in principle on 2026-12-12 (D6 and D8 of the agentic workbench plan) and never built.

## Requirements

- Reuse the run scheduler, ownership, charter and audit. No second system.
- The helper has the same authority as its parent or less, and shares the parent's total budgets.
- Bounded depth. Cancelling the parent cancels the helper.
- No recursive starting of agents and no wider authority: neither is approved.

## Relevant context

ADRs 0076 and 0081; /docs/docs/roadmap/agentic-workbench-validation.md#aw-014-owner.
