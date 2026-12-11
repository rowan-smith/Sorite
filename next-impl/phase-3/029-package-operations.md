# 029 — Package management, version browsing and vulnerability information

Priority: P1. Depends: 028.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 029 and global invariants. Skills: security,integration-testing,performance. Inspect starting points (not exhaustive): dependency service; ide-process; ide-core permission; WebView dependency panel.

## Implementation requirements

Package search/available versions, add/update/remove/restore/fetch, outdated, preview supported manifest/lockfile changes, cancellation/output. Native package managers only; Cargo, NuGet, pip/uv, Maven/Gradle, npm/pnpm/Yarn, Conan/vcpkg. Explicit network/execution permission; lifecycle hooks/build scripts, affected targets and previews; no auto installation/resolution/upgrades. Registry credentials protected, redacted from output/AI. Established advisories/audit sources with provenance/severity/affected versions/remediation; unavailable distinct from clean.

## Acceptance and tests

Controlled local registries/offline fixtures and real tool operations per ecosystem, permission denial/hook sentinel/failed mutation/cancel/manifest change, audit unavailable vs finding, no personal creds. Record missing preview capabilities truthfully.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-09

Package managers are resolved through the shared toolchain service. Package operations stay separate from tool installation (013C): they change the project, need their own permission and never use the managed tool catalogue.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). This package introduces or extends a capability contract, so: the contract has a provider trait and a registry following ADR 0051; the first-party implementation registers through it; a synthetic second registrant is used in tests; views and status items are registered in the presentation registry; state changes are reported as invalidations (ADR 0052), never by a new fingerprint; commands are registered with handlers; every provider method declares an access class, and the caller's restrictions hold through nested calls (ADR 0053); writes go through the unified proposal (ADR 0058); new state lives in a subsystem that owns it (ADR 0054). Nothing contributed runs on the typing or rendering path. Load the platform-contracts skill. Depends on Phase 3A Stage C (PF-016 accepted).

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: actions on the Dependencies nodes and the dependency tool window (U7); changes previewed as reviewed proposals in the editor workspace.** Package operations report progress and results through the notification service; network use follows the existing consent rules.
