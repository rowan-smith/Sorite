# 028 — Dependency discovery, manifest/lockfile navigation and graphs

Priority: P1. Depends: 005, 013, 014, 015, 016, 017.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 028 and global invariants. Skills: architecture,security,performance. Inspect starting points (not exhaustive): language provider metadata; shared schema/lockfile parsers; candidate ide-packages; WebView Dependencies.

## Implementation requirements

Shared direct/transitive graph, requested constraint/resolved version, metadata/source/registry/project owner, duplicate/conflict versions, supported cycle detection, source/docs/artifact inspection, manifest/lockfile navigation both ways. Cargo/NuGet/pip/uv/Maven/Gradle/npm/pnpm/Yarn/Conan/vcpkg. Reuse format parsers and graph from actual native tool output when authorised; do not duplicate incompatible parsers or fake resolution. Static vs resolved/unresolved facts explicit, no automatic execution. Bounded lazy graph/cache/invalidation via watcher.

## Acceptance and tests

Fixtures for each package ecosystem, conflicting versions/cycles, lockfile navigation and supporting-file completion hooks, huge/invalid graph, no network on open, actual graph when authorised.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). This package introduces or extends a capability contract, so: the contract has a provider trait and a registry following ADR 0051; the first-party implementation registers through it; a synthetic second registrant is used in tests; views and status items are registered in the presentation registry; state changes are reported as invalidations (ADR 0052), never by a new fingerprint; commands are registered with handlers; every provider method declares an access class, and the caller's restrictions hold through nested calls (ADR 0053); writes go through the unified proposal (ADR 0058); new state lives in a subsystem that owns it (ADR 0054). Nothing contributed runs on the typing or rendering path. Load the platform-contracts skill. Depends on Phase 3A Stage C (PF-016 accepted).

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: Dependencies nodes inside the project tool window (U7), and a registered right tool window for the dependency graph (U11).** Manifest and lockfile navigation are registered commands.
