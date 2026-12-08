# 028 — Dependency discovery, manifest/lockfile navigation and graphs

Priority: P1. Depends: 005, 013, 014, 015, 016, 017.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 028 and global invariants. Skills: architecture,security,performance. Inspect starting points (not exhaustive): language provider metadata; shared schema/lockfile parsers; candidate ide-packages; WebView Dependencies.

## Implementation requirements

Shared direct/transitive graph, requested constraint/resolved version, metadata/source/registry/project owner, duplicate/conflict versions, supported cycle detection, source/docs/artifact inspection, manifest/lockfile navigation both ways. Cargo/NuGet/pip/uv/Maven/Gradle/npm/pnpm/Yarn/Conan/vcpkg. Reuse format parsers and graph from actual native tool output when authorised; do not duplicate incompatible parsers or fake resolution. Static vs resolved/unresolved facts explicit, no automatic execution. Bounded lazy graph/cache/invalidation via watcher.

## Acceptance and tests

Fixtures for each package ecosystem, conflicting versions/cycles, lockfile navigation and supporting-file completion hooks, huge/invalid graph, no network on open, actual graph when authorised.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
