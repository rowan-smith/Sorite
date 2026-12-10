# 0030: Multi-root workspaces with per-root authority

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint.
- Date: 2026-12-09
- Builds on [0007](./0007-workspace-trust.md) and [0011](./0011-trust-decisions-and-permission-epochs.md) (trust decisions and epochs); Phase 3 task 002

## Context

Until now a window had exactly one folder. Phase 3 needs several folders in one workspace (an app and a library, a service and its client) without weakening the trust model: one folder's grant must never let tools run in, or content leave from, another folder that the user did not trust or chose to keep private.

## Decision

**Ordered roots in the core.** `Ide` holds an ordered list of roots. Each has a session-stable `RootId`, a label that is unique in the workspace and never changes while the root is open, and its own permission epoch. The first root is the *primary* root: single-folder code keeps working against it, so a one-folder workspace behaves exactly as before.

**One owner per path.** A canonical path belongs to the deepest root that contains it (`owner_index`). Links and `..` are resolved before ownership is decided, so one file is one document however it is reached. Language servers, tasks, terminals, the debugger, search, recovery, toolchain choices, project discovery and AI sharing all follow the owning root.

**Authority stays per root.** An `Authorization` carries the owning root and that root's epoch. Work is checked at its actual scope against the owner root's decisions (the [nearest decision wins](../architecture/security.md#permissions) as before). Changing a decision bumps the epoch of every root it can affect (that folder, its ancestors and descendants) and nothing else, so revoking trust in one root stops only that root's work. An unrelated root never inherits a grant; a root under an explicitly restricted folder stays restricted.

**Changes are asynchronous and bounded.** Adding roots and opening a saved workspace resolve paths on a background job; at most one root change runs at a time, a workspace has at most 64 roots, and a result for a workspace that is no longer open is dropped. Removing a root closes the documents only it owned (refused while any has unsaved changes), stops its services, tasks, terminals and debugger, and cancels its pending listings and opens.

**Saved workspaces hold folders only.** A `*.sorite-workspace` file is TOML: `version = 1` and `[[roots]]` with `path` (relative to the file when possible) and an optional `name`. It never stores trust or sharing, which stay in the user's `trust.toml`. The loader rejects files over 64 KiB, unknown fields, other versions and more than 64 roots; a damaged file changes nothing.

**Wire paths.** The WebView bridge keeps workspace-relative string paths. With one root they are unchanged; with several, the first segment is the root's label (`app/src/main.rs`). When the number of roots crosses one, open documents get `documentRenamed`. Folders and workspace files are chosen only in native dialogs; grants for a root are confirmed natively with that root's real path.

## Consequences

- Existing single-folder state (trust, recent folders, toolchain choices, workbench layout) needs no migration: with one root, project ids and keys are unchanged.
- In a multi-root workspace project ids are prefixed with the root label; toolchain choices are keyed by owner root and the unprefixed id, so they survive reordering.
- The agent's workspace tools and multi-file edit plans still work in the primary root only (listed in [limitations](../roadmap/limitations.md)).
- The egui fallback keeps building on the primary root; it gets no multi-root UI ([ADR 0029](./0029-frontend-roles-after-phase-2-5h.md)).

## Alternatives considered

- **One `Ide` per root.** Simple isolation, but one file reached from two roots would be two documents, and every panel would need to merge sessions.
- **The workspace as one trust scope.** Simpler to explain, but a grant for one folder would run tools in every other folder, which the trust model forbids.
- **Storing trust in the workspace file.** Anyone who sends a workspace file could grant themselves execution; rejected as in ADR 0007.
