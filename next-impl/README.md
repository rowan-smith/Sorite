# Phase 2 hardening — before Phase 3

Baseline: 9cc2c89a16a3b99ff56156464cc7599f773e459c (merged Phase 2).
This is a temporary implementation queue, not a new feature phase. The findings come from a targeted static review, not a reproduced exploit or full audit. Do not assume every suspected failure is reproducible. Read AGENTS.md, relevant repository skills, canonical architecture, ADRs and CI strategy first.

Work in numerical order. For each file:
1. Inspect current source and tests, reproduce the issue with deterministic tests where practical; distinguish confirmed defects from hypotheses and accepted limitations.
2. Implement the smallest coherent fix; reuse shared infrastructure; do not rewrite the UI, relax trust, weaken tests or introduce broad dependencies without justification.
3. Add regression coverage, classify new test targets in tools/ci/test-tiers.toml, update canonical docs/ADRs where behaviour changes. Record actual commands/results, environment, remaining risks and rationale in docs/docs/roadmap/phase-2-hardening.md (create it), linking from roadmap navigation as appropriate.
4. Remove only the completed queue file in the same commit after requirements are satisfied, or explicitly document a verified false positive or user-review-required limitation. Do not delete unresolved P0/P1 tasks to make the queue look complete. No fabricated test or benchmark claims.
5. Commit each slice separately. Finish with 012 and remove this README only when all prior work is accounted for. No Phase 3 features, no direct merge to main without review.

Priority labels are review proposals: P0 potential security/data loss; P1 reliability/performance/correctness; P2 maintenance. Functional correctness, security and CI are gates. Performance measurements are advisory only; never add numerical benchmark release/CI gates.

| ID | Topic |
|---|---|
| 001 | Shared workspace-safe file access |
| 002 | Save publication and rollback integrity |
| 003 | Save, recovery and multi-window consistency |
| 004 | Workspace trust and nested projects |
| 005 | AI context privacy and approval binding |
| 006 | Bounded cancellable AI/search work |
| 007 | Process and terminal ownership |
| 008 | Transactions and semantic revision correctness |
| 009 | UI responsiveness and memory accounting |
| 010 | Cross-platform and SDK 11 validation |
| 011 | Repository, documentation and CI hygiene |
| 012 | Integrated acceptance and handoff |

Do not scope-creep into Git, new languages, run profile UI, marketplace, indexing overhaul or other Phase 3 deliverables. Small prerequisite shared interfaces are acceptable if justified.
