# Phase 4H — Performance, reliability and hardening: execution queue

Requested by the owner on 2026-12-09. **Started: the owner accepted Phase 4 and approved the start on 2026-12-27** (/docs/docs/roadmap/phase-4-validation.md#p4-043-owner, with the priorities and the open parts assigned to this queue). Profile first; adopt a change only with a measured benefit, documented trade-offs and correctness regression tests; record unsuccessful experiments. Distribution (015) and rendering (016) packages produce decisions for the owner, not migrations or releases.

Canonical requirements: /docs/docs/roadmap/phase-4h.md. Evidence ledger: /docs/docs/roadmap/phase-4h-validation.md. Programme order and checkpoint protocol: /next-impl/README.md. This directory is a temporary operational queue; permanent documentation lives under /docs/docs/.

## Worker protocol

1. Read AGENTS.md, /.skills/README.md, this README and **only the lowest remaining numbered file** in this directory, then the matching part of the canonical requirements and the skills the file names.
2. Check the file's dependencies against the ledgers and the code. The repository is the source of truth: reuse what exists, do not repeat delivered work, and do not assume planned work was delivered.
3. Implement the smallest cohesive slice that meets every requirement in the file, with error paths, tests and canonical documentation. Record significant decisions as proposed ADRs using the next free ADR number at the time of writing.
4. Run the checks below and record exact commands and real outcomes in the ledger. Never invent a result. Never weaken a test or a security control to pass.
5. Commit as `phase4h(NNN): …` and delete the completed file and its line below in the same commit. A blocked package keeps its file with a blocker note; stop work that depends on it and tell the owner.
6. Stop at every checkpoint marked below and wait for the owner. No merge to main, force push, tag, release, signing or publication.

## Checks

- Rust: `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked` for affected crates (flags as CI uses them).
- WebView workbench, when touched: in `apps/desktop-web` run `npm ci`, `npm run check`, `npm test`, `npm run build`, then the locked cargo clippy and tests in `src-tauri` and `session-host`.
- Classify new test targets in `tools/ci/test-tiers.toml`; follow /docs/docs/testing/ci-strategy.md for which tier runs when. Real tools and other operating systems run in the extended tier at checkpoints.
- Docs: `cd docs && npm ci && npm run build`. Never commit generated output.
- Performance numbers are advisory and are never a CI, merge or release gate. Deterministic resource-safety checks may gate.

## Order

- 001: Benchmark methodology, workloads and post-Phase 4 baseline (`001-methodology-corpus-baseline.md`; depends: Phase 4 accepted by the owner (P4-043))
- 002: Performance regression infrastructure (`002-regression-infrastructure.md`; depends: P4H-001)
- 003: Native hardware benchmarking (`003-native-hardware-benchmarks.md`; depends: P4H-001)
- 004: Startup, time to usable editor and semantic readiness (`004-startup-readiness.md`; depends: P4H-001)
- 005: Binary transport for large documents (`005-binary-ipc-large-documents.md`; depends: P4H-001)
- 006: Memory allocator evaluation (`006-allocator-evaluation.md`; depends: P4H-001)
- 007: Adaptive editor view lifecycle (`007-adaptive-editor-view-lifecycle.md`; depends: P4H-001)
- 008: Native WebView idle and rendering overhead (`008-webview-idle-overhead.md`; depends: P4H-001, P4H-003)
  - **Checkpoint: stop for owner review.** Core efficiency experiments (001–008): review of evidence, adopted and rejected changes, and regression results before the wider-system packages.
- 009: Background work, indexing and search at scale, watcher efficiency (`009-background-work-scale.md`; depends: P4H-001)
- 010: Language-service, debugger and process-tree resource governance (`010-service-resource-governance.md`; depends: P4H-001)
- 011: Cache sizing and eviction audit (`011-cache-sizing-eviction.md`; depends: P4H-001)
- 012: Binary and archive size (`012-binary-size.md`; depends: P4H-001)
- 013: Security hardening of outstanding limitations (`013-security-hardening.md`; depends: P4H-001)
- 014: Reliability and data integrity under stress (`014-reliability-data-integrity.md`; depends: P4H-004 to P4H-013)
  - **Checkpoint: stop for owner review.** System-level hardening (009–014): security and data-integrity findings resolved or explicitly accepted by the owner.
- 015: Distribution architecture assessment (`015-distribution-architecture.md`; depends: P4H-012)
- 016: Evidence-based rendering architecture reassessment (`016-rendering-reassessment.md`; depends: P4H-003 to P4H-008)
- 018: Agent Effectiveness Benchmark (`018-agent-effectiveness-benchmark.md`; infrastructure prepared in Phase 4; model-driven runs need the owner's consent, authentication and cost decisions)
- 017: Full performance assessment and Phase 4H acceptance (`017-performance-assessment-acceptance.md`; depends: All Phase 4H packages complete or deferred by the owner)
  - **Checkpoint: stop for owner review.** End of Phase 4H. Phase 5 does not start without the owner's approval.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md). P4H-001, P4H-002 and P4H-017 include the unified UI's measures (U20) and compare them with the UI-001 baseline.

## Amendment 2026-12-17: verification policy and frontend roles (ADR 0098)

Standing owner decisions ([ADR 0098](/docs/docs/adr/0098-verification-policy-and-frontend-roles.md)). No package in this queue stays open solely because owner-run, manual hardware or physical-machine evidence is unavailable. Such checks (hardware performance, manual accessibility and screen readers, input methods, GPU, scaling, HiDPI and multi-monitor, physical install and launch, manual OS integration, owner-run kit items) are deferred, not waived, to the final Phase 5 production qualification checkpoint (FINAL-000, `next-impl/phase-5-final/000-deferred-owner-hardware-verification.md`); a package lists any such item there and closes on its automated evidence. Automated correctness, security, integration and applicable CI verification remain mandatory and are not weakened. The native frontend is the default desktop IDE; the WebView frontend is the foundation for the future browser and cloud IDE. No public release is authorised.

## Amendment 2026-12-19: Phase 4E follows

Requested by the owner on 2026-12-19. Phase 4E (first-party extensions, `../phase-4e/`) now sits between Phase 4H and Phase 5. After P4H-017 is accepted, the next queue is Phase 4E, not Phase 5. P4H-017 asks the owner whether to run Phase 4E if no extension packages are queued by then.

## Amendment 2026-12-23: contextual extension profiles and recommendations

Include contextual recommendation profiles (P4-035) in P4H-004/009/010 and the P4H-017 assessment, without changing phase order. Measure the shared mechanism before Phase 4E adds catalogue entries. Record outcomes and carried work; numbers remain advisory.

## Amendment 2026-12-23: adaptive hybrid intelligence

Standing owner-authorised requirements: /docs/docs/architecture/adaptive-hybrid-intelligence.md. P4H-001/002 matched baseline/regression workloads; 004/009 activation/routing/cancellation; 010/011 upstream settings, process tree, retention/cache audit; 017 independent comparison and owner decision on defaults. Apply the specification to each named package. No numeric CI gate.
