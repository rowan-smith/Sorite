---
name: language-intelligence
description: Design language profiles, semantic services, navigation, refactoring or build integration.
---
# language intelligence

- Inspect existing language contracts and workspace/document ownership. Keep language-specific semantics out of the shared core.
- Compare compiler APIs, LSP, DAP, Tree-sitter and custom integrations against required capabilities; distinguish syntax parsing from semantic correctness.
- Define capability negotiation, lazy activation, idle eviction, crash recovery and bounded resources. Preserve polyglot workspace correctness and shared editor state.
- Use versioned document snapshots, incremental updates, request cancellation and stale-result rejection. Respect encoding/position conversions and unsaved buffers.
- Ensure refactorings validate edits and support preview, undo and cross-file consistency. Treat build/test execution as a trust-sensitive action.
- Test real language fixtures, malformed input, rapid edits, multi-root workspaces and server failures as applicable. Measure language-service subprocess resources and document contracts under /docs/docs/.
- Language providers follow ADR 0042 and the provider header of /docs/docs/architecture/platform/interfaces.md: ecosystem code in its own crate, shared types from `ide-contracts`, file names to watch, lens commands and launch environments declared by the provider, never listed in the core, `ide-process` or a frontend.
- Language servers and debug adapters use the shared supervised-service policy and carry an execution target; no workspace service call is synchronous, and results from an old epoch are dropped after reconnection.
- Local unsaved editing state is immediately responsive and authoritative for the user's pending edits; remote persistence, semantic synchronisation and conflict resolution belong to P4-039.
