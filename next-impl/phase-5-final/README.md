# Final integrated acceptance: execution queue

The last package of the programme. Starts only after the owner accepts Phase 5 (P5-020).

Canonical requirements: /docs/docs/roadmap/remaining-roadmap.md. Evidence ledger: /docs/docs/roadmap/final-acceptance.md. Programme order and checkpoint protocol: /next-impl/README.md. This directory is a temporary operational queue; permanent documentation lives under /docs/docs/.

## Worker protocol

1. Read AGENTS.md, /.skills/README.md, this README and **only the lowest remaining numbered file** in this directory, then the matching part of the canonical requirements and the skills the file names.
2. Check the file's dependencies against the ledgers and the code. The repository is the source of truth: reuse what exists, do not repeat delivered work, and do not assume planned work was delivered.
3. Implement the smallest cohesive slice that meets every requirement in the file, with error paths, tests and canonical documentation. Record significant decisions as proposed ADRs using the next free ADR number at the time of writing.
4. Run the checks below and record exact commands and real outcomes in the ledger. Never invent a result. Never weaken a test or a security control to pass.
5. Commit as `final(NNN): …` and delete the completed file and its line below in the same commit. A blocked package keeps its file with a blocker note; stop work that depends on it and tell the owner.
6. Stop at every checkpoint marked below and wait for the owner. No merge to main, force push, tag, release, signing or publication.

## Checks

- Rust: `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked` for affected crates (flags as CI uses them).
- WebView workbench, when touched: in `apps/desktop-web` run `npm ci`, `npm run check`, `npm test`, `npm run build`, then the locked cargo clippy and tests in `src-tauri` and `session-host`.
- Classify new test targets in `tools/ci/test-tiers.toml`; follow /docs/docs/testing/ci-strategy.md for which tier runs when. Real tools and other operating systems run in the extended tier at checkpoints.
- Docs: `cd docs && npm ci && npm run build`. Never commit generated output.
- Performance numbers are advisory and are never a CI, merge or release gate. Deterministic resource-safety checks may gate.

## Order

- 000: Deferred owner-run and physical-hardware verification (`000-deferred-owner-hardware-verification.md`; depends: P5-020 accepted by the owner; owner decision 2026-12-17)
- 001: Final integrated acceptance and daily-driver readiness review (`001-integrated-acceptance-readiness.md`; depends: P5-020 accepted by the owner)
  - **Checkpoint: stop for owner review.** End of the planned programme. Further work is ticket-driven.

## Amendment 2026-12-11: unified UI integration

FINAL-001 includes the unified-UI implementation report (U24 of /docs/docs/roadmap/unified-ui.md).
