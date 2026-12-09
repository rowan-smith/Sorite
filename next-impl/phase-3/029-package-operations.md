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
