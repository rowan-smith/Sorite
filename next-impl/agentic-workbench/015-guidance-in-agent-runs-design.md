# AW-015 — Design: chosen instructions and skills in agent runs

**Task identifier:** AW-015. **Queue:** agentic workbench. **Priority:** P1. **Checkpoint: stop for the owner. Design only; today's restriction stays until it is approved.**

## Objective

Owner request of 2026-12-26 (/docs/docs/roadmap/agentic-workbench-validation.md#aw-014-owner). Agent definitions, instructions and skills of the project that the person chose explicitly can go into agent runs.

## Relevant architectural context

ADRs 0056, 0076, 0081, 0115; ledger /docs/docs/roadmap/phase-4-validation.md#p4-035a; `crates/ide-core/src/guidance/`, the context pipeline, the request preview and the charter dialog.

## The design must

- Show the instructions that apply and the chosen skills before a run begins, with source, scope, revision, why each is included and what it takes of the context budget.
- Bind the content to its reviewed revision and digest, and keep one snapshot for the whole run.
- Ask for a review before changed instructions enter an active or a later run.
- Support cancellation and taking the permission back.
- Never let instructions widen authority or change the charter.
- Apply the sharing, secret exclusion and provider consent of ordinary conversation context.
- Read metadata only when needed, and include only what was chosen or is in scope and reviewed.

## Boundaries

- No second configuration of agents, store of prompts, permission model or runtime for skills. Files of personal folders are never sent.

## Placement

With AG-020, after DS-007. It blocks no reliability, security or platform work.

## Completion

- An amendment proposed to ADR 0115, the tests that would be mandatory, and a decision card. Commit `workbench(AW-015): …`; this file stays until the owner has decided.
