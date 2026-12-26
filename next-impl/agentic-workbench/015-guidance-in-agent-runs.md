# AW-015 — Chosen instructions, skills and one agent definition in agent runs

**Task identifier:** AW-015. **Queue:** agentic workbench. **Priority:** P1. After AG-020. **Checkpoint: stop for the owner before activation in product builds.**

**State (2026-12-26): built for test builds** (/docs/docs/roadmap/agentic-workbench-validation.md#aw-015-built). Open: the independent review in P4-041 with the gaps marked there, then the owner's decision about product builds.

## Objective

Build the amendment of [ADR 0115](/docs/docs/adr/0115-agent-skill-capability-management.md#agent-runs-amendment), accepted by the owner on 2026-12-26 (/docs/docs/roadmap/agentic-workbench-validation.md#aw-015-owner).

## Requirements of the owner

- Explicit selection, review of the exact text, a snapshot bound to the revision, and the limits of the design.
- No model request before the exact transmitted content is approved.
- No instruction of a repository can widen authority.
- Changed instructions need a new review.
- Taking a file back cancels the requests in flight it affects and removes the text from later requests.
- Context usage counts the repeated cost of the instructions over the whole run.
- Permissions and behaviour of external agents stay as they are.
- Files of personal folders stay on this computer.
- Reviewed instructions are never summarised silently, and no savings are claimed. Token use and the effect of provider prompt caches are measured in P4H-018.

## Completion

- The twelve mandatory tests of the amendment, ledger section #aw-015, commit `workbench(AW-015): …`, a decision card about activation. This file stays until that decision.
