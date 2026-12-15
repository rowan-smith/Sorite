# 0092: AI adapters on their own threads; core-run workflows and checked tool schemas

- Status: Proposed (2026-12-15), Phase 3 036
- Date: 2026-12-15
- Builds on [0056](./0056-ai-platform-and-interoperability.md) (AI platform, interoperability seam) and the Phase 3A checkpoint decision F-2 ([ledger](../roadmap/phase-3a-validation.md#owner-decisions-2026-12-11)); design: [AI platform](../architecture/platform/ai-platform.md), [AI](../architecture/ai.md)

## Context

The interoperability seam (`ExternalAgent`, `ExternalToolSource`, PF-015) called adapters directly on the owner thread. The owner accepted F-2 at the Phase 3A checkpoint: before any real external adapter, blocking work must leave the owner thread, communication must be bounded and asynchronous, and stalls, floods and late results must be shown not to hurt editing. Phase 3 036 also adds version-control, coverage and profile workflows, and asks for provider-contributed tools with validated schemas.

## Decision

1. **Every registered adapter runs on its own thread.** The host wraps adapters in `ide_ai::isolation::{IsolatedAgent, IsolatedToolSource}`. The owner only does `try_send`/`try_recv` on bounded queues (64 commands, 64 outputs). The worker asks an agent for a request only while the queue to the owner has room. It polls a tool source only while calls are open, and it sleeps when it has nothing to do. Agent requests carry their run's epoch, so requests from cancelled or earlier runs are dropped. A full command queue is refused at once. Stalled runs end by cancellation or their wall-clock limit. Closing the AI session releases every adapter. The trait stays an internal seam. A thread stuck inside an adapter cannot be reclaimed in-process, so a real adapter still needs an out-of-process host, with its own ADR and approval.
2. **External tool schemas are untrusted data with a checked subset.**
   - Schema check:
     - the top level describes an object;
     - at most 16 KiB and 12 levels deep;
     - references are local (`#/…`) only;
     - no remote `$id`/`$anchor`;
     - schemas are never fetched.
   - Argument check, before anything is sent:
     - required properties are present;
     - primitive types match;
     - `additionalProperties: false` is honoured.
3. **New workflows are registry entries run by the core.**
   - The entries: Generate Commit Message, Explain Merge Conflict, Explain Coverage and Explain Profile.
   - They are core command handlers, so frontends add no code. A frontend only lists them.
   - They are read-only. None proposes edits, calls tools, commits or changes version control.
   - Each prepares the usual preview before anything is sent.
4. **Changes context includes bounded diffs of open files.** The diffs are the gutter's provider-neutral hunks against the provider base: shared files only, at most 600 lines. Files that are not open are listed by status only, and the context says so.

## Alternatives considered

- **Async trait methods with a runtime.** That would bring a runtime into the seam and still not stop a blocking adapter. Threads with bounded channels are simple, and each stall is confined to one adapter.
- **A full JSON Schema validator crate.** It would be a larger dependency with remote-reference features to turn off. The subset covers what the host relies on, and the source must still treat its input as untrusted.
- **Diffs for every changed file.** Reading bases for unopened files on the owner thread would block. A background diff pass per request is future work if needed.

## Consequences

- A hung, slow or flooding adapter can't delay typing. Regression tests demonstrate each F-2 property (`ai_interop`, `ide-ai` isolation tests, `foundations`).
- Every registered adapter costs one idle thread.
- Commit messages and reviews see real changed lines for open files. For unopened files they see status only.
