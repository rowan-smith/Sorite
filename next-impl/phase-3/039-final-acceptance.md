# 039 — Independent final acceptance and advisory performance assessment

Priority: P0/P1. Depends: 001, 002, 003, 004, 005, 006, 007, 008, 009, 010, 011, 012, 013, 014, 015, 016, 017, 018, 019, 020, 021, 022, 023, 024, 025, 026, 027, 028, 029, 030, 031, 032, 033, 034, 035, 036, 037, 038.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 039 and global invariants. Skills: code-review,end-to-end-testing,cross-platform-testing,accessibility-testing,performance,security,documentation. Inspect starting points (not exhaustive): All affected subsystems, CI, docs validation; desktop-web primary and egui fallback checks.

## Implementation requirements

Independent requirement-by-requirement audit, no placeholder acceptance. Mixed multi-root fixture Rust Cargo, .NET multi-project, Python venv, Java Maven/Gradle, JS/TS, native C/C++, multiple Git repos including nested/submodule/worktree, YAML/TOML/JSON/JSONC/Markdown/lockfiles/nested ignore/EditorConfig/local+built-in schema. Per ecosystem real discovery/lazy service/edit completion diagnostics nav/advanced features/build-run-test/test explorer coverage/debug and prediction/artifact/dependency and controlled package operation/real profiling/authorised AI and AI-off/cleanup. Shared Git stage/commit/graph/blame/submodule update/worktree/merge, multi-root trust, transaction undo/history, watchers overflow, compound concurrent debug, resource monitor, welcome/history/toolbar/profile/context menus/rails/layout/splash, supporting schema/lock nav/EditorConfig/offline, approved packaged launch. Native runtime/IME/DPI/accessibility checks, fallback builds and security tests. Mandatory functional/build/security checks pass. Compare advisory metrics against Phase 2/2.5H: cold/warm startup first frame/useful, idle/process-tree PSS/RSS/CPU, six-language activation, typing/presentation/large lines/tab switch, watchers/search/Git/graph, schema/lockfile cache, artifacts/debug prediction, test/package/AI cancellation, profiler/monitor overhead/cache cleanup. Reproducible workload/environment, separate tool/inference/network/shared/peak metrics; no invented results or hard performance gates. Record per-language/supporting-format capability matrix (implemented/unsupported/deferred/unverified), approved P2 deferrals, known limits, platform and security evidence, release-readiness recommendation. No publication. Independent owner review required before final deletion.

## Acceptance and tests

Run applicable fast/deep/extended real tools and native workflows; record commands, exact outcomes, environmental limits and open blockers; no deleting task until acceptance and independent approval. Preserve permanent spec/ledger and unrelated Phase 2.5 queue.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. STOP for independent review after this package; do not continue without approval.

## Amendment 2026-12-09

Also trace 013A–013E and every "Amendment 2026-12-09" section, and verify the language compatibility matrices cell by cell against evidence. Phase 4 starts with its own reconciliation (P4-001), which relies on this report.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The acceptance trace includes the unified-UI amendments of this queue and the inventory status in unified-ui-validation.md: every Phase 3 capability is reachable from the unified shell or listed as unavailable with its reason.

## Amendment 2026-12-16: mandatory owner requirements carried from 035 and 036

- **Linux perf on a capable runner (mandatory).** The real perf profiling tests (`profiling_real`, run with `PERF_CAPABLE_REQUIRED=1`) must pass on a Linux machine whose kernel allows the provider's recording. Hosted runners that refuse it report the environment as unavailable; that report is not acceptance. Without this evidence Phase 3 is not finally accepted.
- **macOS IPC fuzz timeout (backlog P2-8)** is investigated before this package, or recorded with its evidence and moved to P4H-014 with the owner's approval.
- **E-06** is not integrated into product builds unless its final approval, after the independent soundness review, is recorded.

## Amendment 2026-12-16: carried from the 038 checkpoint

The owner closed 038 with an intermediate verification exception (Maven Central HTTP 429 on the java leg, not a pass). The 039 acceptance trace must show, or list as outstanding with evidence:

- a successful extended CI run on the reconciled checkpoint revision (java leg re-run with the existing pinned dependencies and unchanged assertions);
- verification of all eight development archives: checksums, build metadata, notices, version and launch smoke tests;
- archive reproducibility (verified locally) kept distinct from independent binary reproducibility (not verified);
- physical-hardware performance; real Linux perf on a capable machine; cross-platform integration and correctness; security and resource lifecycle verification; an independent requirements-to-evidence reconciliation;
- the native frontend queue's latest startup and hardening evidence.

Phase 3 is not declared finally accepted while mandatory verification remains outstanding. Phase 4 scope is unchanged. Stop after 039 for independent owner review.

## Amendment 2026-12-17: MV-3 reopened

The owner reopened 039 and MV-3 (11:16Z). The macOS and Windows results for Rust, .NET and Python (run 50027591970) are valid but partial. Complete on macOS and Windows, on CI: Rust, .NET, Python, Java, JavaScript/TypeScript and C/C++, with the applicable real-tool workflows (language-server integration, diagnostics, build, execution, testing, debugging); representative real-tool workflows through the native workbench, not only backend tests. Keep passing evidence and do not repeat equivalent checks. Produce a platform-by-ecosystem matrix linked to CI evidence; document unsupported capabilities, environmental limits and outstanding failures; do not narrow acceptance criteria to match completed work. MV-3 stays partially verified until the automated criteria are met. Hardware, physical-interaction and owner-run checks stay deferred to the end of Phase 5.
