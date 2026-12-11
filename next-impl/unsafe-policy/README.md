# Unsafe exception policy: proposed implementation queue (UP-001 to UP-008)

**Status: proposed, not approved. Nothing here may start without the owner's approval of ADR 0064 and of this queue.** Temporary operational queue (the same exception to AGENTS.md as the other next-impl queues); permanent documentation lives in /docs/docs/.

Sources: ADR 0064 (/docs/docs/adr/0064-unsafe-rust-exception-policy.md), the register (/docs/docs/development/unsafe-exceptions.md) and the limitations review (/docs/docs/roadmap/unsafe-exception-review.md), written from `claude/project-thread-yyz7ay` at `6f35b83`.

## Who executes it, and when

These packages touch `ide-process`, `ide-core`, CI and a new leaf crate, which the Phase 3 queue owns. Proposed: the Phase 3 queue owner runs them at a safe integration point the owner chooses, never in parallel on the same crates. They must not interrupt the current Phase 3 package or the native frontend queue. UP-001 and UP-002 come first; the others are independent of each other after that.

| Package | What | Needs |
|---|---|---|
| UP-001 | Adopt the policy in the canonical docs and skills | ADR 0064 accepted |
| UP-002 | CI enforcement: lints, register mirror, boundary check, cross-platform clippy | UP-001 |
| UP-003 | Bring E-01 (`ide-private-file`) under the policy | UP-002 |
| UP-004 | E-02: Windows suspended start and job assignment | UP-002, E-02 approved |
| UP-005 | Windows safe path pinning for reads and saves (no `unsafe`) | UP-002 |
| UP-006 | E-03: Windows handle-based save publication | UP-005 result, E-03 approved |
| UP-007 | Unix session ownership without `unsafe` (evaluate, maybe adopt) | UP-002 |
| UP-008 | Amend P4H-006 (allocator) with the policy | UP-001 |

## Worker protocol

1. Read AGENTS.md, /.skills/README.md (rust-engineering, security, cross-platform-testing, concurrency-testing, ci-cd), this README and only the lowest remaining file, then ADR 0064 and the review section it names.
2. The repository is the source of truth: names here are proposals unless marked existing.
3. Every `unsafe` block is reviewed by someone who did not write it before the commit is pushed; record who in the ledger.
4. Record evidence (commands, real outcomes, platforms exercised, what was not exercised) in a ledger section "Unsafe policy" of /docs/docs/roadmap/phase-3-validation.md. Never invent a result; benchmark numbers are advisory, never a gate.
5. Commit as `unsafe(NNN): ...`, deleting the package file and its line above in the same commit. Stop and ask the owner if a package needs `unsafe` beyond what its register entry approves.

## Checks

- `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked` for affected crates.
- For Windows code here: `cargo clippy --locked --target x86_64-pc-windows-gnu -p <crate> --all-targets -- -D warnings` locally, and the Windows CI job (tests on `windows-latest`) before claiming done.
- The unsafe boundary check (after UP-002).
- Docs: `cd docs && npm ci && npm run build`.
