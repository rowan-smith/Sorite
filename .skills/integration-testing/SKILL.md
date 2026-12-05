---
name: integration-testing
description: Validate subsystem contracts, protocols and real component interactions.
---
# integration testing

- Identify the actual contract and dependencies under test. Prefer real components with controlled fixtures; substitute external services at explicit boundaries.
- Cover document versions, stale results, cancellation, process termination, retries and malformed messages where applicable. Validate LSP/DAP position encodings and lifecycle when relevant.
- Use isolated temporary workspaces, bounded timeouts and explicit readiness signals; clean up processes and files even on failure.
- Keep a small fast subset for pushes; run broader integration coverage on ready PRs and scheduled checks. Account for transitive dependencies.
- Report setup, commands, observed results and missing coverage; avoid testing against live user data.
