# Unsafe exception policy: implementation queue (UP-001 to UP-008)

**Status: approved by the owner on 2026-12-11 with the amendments recorded in ADR 0064 ("Owner decision"); revised queue accepted at 09:21Z with UP-002 additions (aggregate CI result that fails on skipped required jobs, CODEOWNERS, exact ruleset steps, honest approval wording). No further planning review needed.** UP-001, UP-002 and UP-003 run together at the next safe integration point. UP-004 and UP-005 run alongside Phase 3 hardening. UP-006 stays gated on UP-005's findings and a separate approval. UP-007 is investigative. UP-008 amends the existing Phase 4H evaluation. Temporary operational queue (the same exception to AGENTS.md as the other next-impl queues); permanent documentation lives in /docs/docs/.

Sources: ADR 0064 (/docs/docs/adr/0064-unsafe-rust-exception-policy.md), the register (/docs/docs/development/unsafe-exceptions.md) and the limitations review (/docs/docs/roadmap/unsafe-exception-review.md), written from `claude/project-thread-yyz7ay` at `6f35b83`.

## Who executes it, and when

These packages touch `ide-process`, `ide-core`, CI and a new leaf crate, which the Phase 3 queue owns, so the Phase 3 queue owner runs them, never in parallel with another queue on the same crates. They must not interrupt the current Phase 3 package or the native frontend queue.

**Branch integration.** The policy documents are on `claude/project-thread-kwy321` (documentation only). At the next safe integration point the Phase 3 queue owner merges that branch into `claude/project-thread-yyz7ay` (expected conflicts: only `docs/docs/adr/index.md` and `docs/sidebars.js`), then starts UP-001 to UP-003. Changes to `ide-process`, `ide-core` or CI files that the native frontend queue also touches are announced to that thread first, as for other shared-crate changes.

| Package | When | Gate |
|---|---|---|
| UP-001 Adopt the policy in the canonical docs, skills and 036 | Next safe integration point, with UP-002/003 | Approved |
| UP-002 Compiler-first enforcement, register mirror, boundary check, cross-platform Clippy | Same, landed together with UP-003 | Approved |
| UP-003 E-01: handle-based access lists, policy gaps | Same, landed together with UP-002 | Approved |
| UP-004 E-02: Windows suspended start and job assignment | Alongside Phase 3 hardening, after UP-002 | Approved in principle; ships only after independent soundness review |
| UP-005 Windows safe path pinning for reads and saves (no `unsafe`) | Alongside Phase 3 hardening, after UP-002 | Approved |
| UP-006 E-03: Windows handle-based save publication | Only after UP-005's findings | **Separate owner approval required** |
| UP-007 Unix session ownership without `unsafe` | Investigative, any time after UP-002 | Approved as investigation; no exception |
| UP-008 Amend P4H-006 (allocator) with the policy | With UP-001 (documentation) | Approved |

## Worker protocol

1. Read AGENTS.md, /.skills/README.md (rust-engineering, security, cross-platform-testing, concurrency-testing, ci-cd), this README and only the lowest remaining file, then ADR 0064 and the review section it names.
2. The repository is the source of truth: names here are proposals unless marked existing.
3. Every `unsafe` block is reviewed by someone who did not write it before the commit is pushed; record who in the ledger.
4. Record evidence (commands, real outcomes, platforms exercised, what was not exercised) in a ledger section "Unsafe policy" of /docs/docs/roadmap/phase-3-validation.md. Never invent a result; benchmark numbers are advisory, never a gate.
5. A guarantee is never recorded as delivered until a test or reproducible demonstration on the real platform shows it.
6. Commit as `unsafe(NNN): ...`, deleting the package file and its line above in the same commit. Stop and ask the owner if a package needs `unsafe` beyond what its register entry approves.

## Checks

- `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked` for affected crates.
- For Windows code here: `cargo clippy --locked --target x86_64-pc-windows-gnu -p <crate> --all-targets -- -D warnings` locally, and the Windows CI job (tests on `windows-latest`) before claiming done.
- The unsafe boundary check (after UP-002).
- Docs: `cd docs && npm ci && npm run build`.
