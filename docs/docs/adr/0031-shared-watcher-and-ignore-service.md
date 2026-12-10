# 0031: One watcher and one ignore service for every consumer

- Status: Accepted by the owner on 2026-12-10 at the Phase 3 013E checkpoint.
- Date: 2026-12-09
- Builds on [0030](./0030-multi-root-workspaces.md) (roots); Phase 3 task 003

## Context

Until now external changes were noticed only when the window regained focus, ignored files were decided by a list of folder names, and each consumer (Explorer, Find in Files, project discovery, AI tools) walked the file system with its own rules. Phase 3 adds Git, supporting files and more languages, all of which need to know what changed and what is ignored. Separate watchers and matchers would disagree, multiply resource use and make workspaces with large build or dependency folders slow.

## Decision

**One exclusion service.** `ide_core::exclusions` holds Git-ignore, tracked status and indexing exclusion as three separate answers, with a per-consumer policy (`Consumer::Explorer`, `Search`, `Scan`). Git rules are matched with the `ignore` crate's gitignore matcher (the matcher ripgrep uses) rather than a new implementation; tracked status comes from a small, bounded reader of `.git/index`. It is explicitly not a security boundary: AI sharing and workspace trust stay separate permissions.

**One watcher, folders not trees.** `ide_core::watch` uses `notify` with non-recursive watches on the folders someone looks at (roots, `.git`, open documents' folders, project folders, loaded Explorer folders). Ignored and excluded folders are polled, links out of the workspace are not watched, and both native and polled sets have budgets. Events are debounced and applied as one batch; overflow or lost events become a full rescan. When the platform watcher is unavailable, polling takes over.

**Search reads the editor, not only the disk.** Find in Files searches open documents from snapshots of their current text, takes include/exclude globs and an *include ignored* switch, and streams partial results. Workspace symbols are asked of the running language servers only; no index of our own is built.

## Consequences

- External changes appear without a focus change; clean documents reload, dirty ones are flagged, never replaced.
- The number of OS watches grows with what is open, not with the workspace size; recursive watches on large trees (and inotify limits) are avoided.
- Later tasks (Git 006–010, supporting files 013) subscribe to the same batches through version counters instead of adding watchers.
- New dependencies: `notify` (CC0-1.0, an exception in `deny.toml`), `ignore` and `globset` (MIT OR Unlicense).
- Symbol search depends on a server that is running and offers `workspace/symbol`; with none, the UI says so.

## Alternatives considered

- **Recursive watches per root.** Simplest, but watches every build and dependency folder, hits inotify limits on large trees, and on macOS reports changes across the whole tree.
- **Our own gitignore matcher.** Avoids a dependency, but Git's rules (negation, anchoring, escapes, case) are subtle; the `ignore` crate is widely used and tested against Git. Our tests compare decisions with `git check-ignore`.
- **A persistent search index.** Faster repeated searches, but adds memory, disk and invalidation work that measurements do not yet justify; revisit with data.
