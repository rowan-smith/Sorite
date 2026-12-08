# 005 — Versioned capability, schema and command contracts

Priority: P0/P1. Depends: 001, 002.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 005 and global invariants. Skills: architecture,extensions-and-theming,language-intelligence,security. Inspect starting points (not exhaustive): ide-languages provider; ide-extensions manifests; ide-core commands; apps/desktop-web/session-host; generated bridge contract.

## Implementation requirements

Extend narrowly scoped capability-specific contracts for advanced semantic features, inspections/refactor, project templates and execution suggestions, debug/prediction, testing/coverage, packages, artifacts, profiler, docs, supporting-file format/embedded regions/schema contribution, AI context and typed tools, theme/decorations and contextual commands. Stable qualified IDs/versioning, explicit Unsupported, old manifest migration, independent activation/disable with resource cleanup; no giant provider trait or unrestricted executable extension runtime. Registry command metadata: label, description, icon, category, default shortcut, selection context, capabilities, availability, permission and handler. One command path for main menu, palette, keys, toolbar, rails and context menus. Validate all registrations and bridge inputs. Candidate ide-vcs/ide-artifacts/ide-test/ide-packages/ide-profiler crates only if justified, no cycles.

## Acceptance and tests

Old/new manifests, unavailable role, duplicate/wrong IDs, extension disable with in-flight work, contributed command context/permissions, contract generation and version skew. Document owner/consumer relationships.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. STOP for independent review after this package; do not continue without approval.
