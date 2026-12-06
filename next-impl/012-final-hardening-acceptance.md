# 012 — Integrated hardening acceptance and Phase 3 handoff

Do not mark complete until 001–011 are resolved or an explicit user-review-required blocker is recorded. Keep unresolved high-priority task files; no automatic merge.

- Review change set for architecture ownership, unsafe code/dependency changes, permission boundaries, data loss, races, bounded work, meaningful tests. Run fmt, clippy --workspace --all-targets --locked -- -D warnings, cargo test --workspace --locked, CI selector tests, docs build, cargo deny check (if available; otherwise CI). Run relevant opt-in real suites and desktop smoke with actual supported tools; repeated race tests use deterministic barriers/fault injection where possible.
- Integrated scenario: mixed workspace, nested restricted child, AI off and enabled with fixture, stale requests, agent search/read/approval, concurrent external save, recovery interruption, language-server crash, terminal/task/debug revoke, close/switch and cleanup. Assert no outside data shared, no unapproved execution and no lost buffer or stale result within tested guarantees.
- Record exact commit(s), tests/commands and results, reproducible advisory performance, platform/SDK/hosted-provider limitations and unresolved issues in docs/docs/roadmap/phase-2-hardening.md. Link from roadmap; update Phase 2 evidence only where necessary, preserve original results. Identify remaining Phase 3 follow-ups explicitly.
- Request review on the hardening branch. Delete this file and README only if queue completion criteria met; no Phase 3 implementation yet, no merge without user review.

Exit: no known unaddressed P0 issue accepted silently; P1 limitations explicitly justified and reviewed; required functional/security checks green; advisory performance assessed, not a gate. Report blockers honestly.
