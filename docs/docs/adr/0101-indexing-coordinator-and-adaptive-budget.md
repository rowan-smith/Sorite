# 0101: Indexing coordinator, invalidation model and adaptive budget

- Status: Proposed (P4-004, 2026-12-19). Formal acceptance at the P4-006 owner checkpoint (indexing foundation).
- Date: 2026-12-19
- Builds on: [0014](./0014-revision-safe-async-core.md) (revisions), [0031](./0031-shared-watcher-and-ignore-service.md) (watcher), [0054](./0054-subsystem-ownership.md) (subsystems), [0100](./0100-index-store-engine-and-layout.md) (index store)

## Context

Phase 4 fills persistent indexes (file names, text, symbols, projects, dependencies, tests) from the workspace. Without one coordinator each index would walk the folders, watch for changes and compete for the CPU on its own, and a crash or a removed folder would leave each to recover in its own way. On 2026-12-19 the owner also made **adaptive, resource-aware indexing** a standing requirement: scheduling, concurrency, batching and cache budgets follow CPU, memory pressure, interaction, battery, thermal pressure and competing work, with bounded scheduling, backpressure, hysteresis and fairness, without constant polling, and never silently reducing completeness.

## Decision

1. **One coordinator per session**, on its own thread (`ide-core` `indexing`), started only when an indexer is registered, a folder is open and the index store is open. It stops when the folders change, on shutdown (joined for at most 2 s) and when nothing is registered. The session owner thread only sends commands (a bounded channel of 1,024; a full channel sets an overflow flag that turns into a full reconciliation) and reads a published status.
2. **Indexers declare, the coordinator derives.** An indexer gives an id, an output family, the file extensions it reads, the manifest file names that affect it and a maximum file size (`IndexerSpec`), and a pure `index(path, bytes) -> entries`. From these the coordinator decides which files to read, which indexers to run on a changed file, and which subtree to re-index when a manifest changes. No indexer watches files or walks folders.
3. **Checkpoints are the stamps.** The `sorite.index.files` family holds, per root (an 8-byte hash of its path), a stamp per file (size, modification time, state, and the schema of each indexer that read it) and the listing of each folder. Indexer outputs are written in the same batch as, and before, the stamps they belong to. A killed session therefore resumes from the last committed batch: an unchanged file with a current stamp is not read again.
4. **Work is reconciliation, not rescans.** A unit of work is a file, or a folder to reconcile (list once, compare with its stored listing and stamps, queue what changed, then queue its subfolders). Initial indexing, watcher overflow, a rescan request and a manifest change are all folder reconciliations. Watcher events become file work. There is no periodic rescan.
5. **Priorities with fairness.** Six classes, highest first: active document, visible documents, open projects, dependencies, interactive queries, background. A class that has waited through 8 picks of others is served next, so nothing starves. The queue is bounded (100,000 items): when it is full, file work is coarsened into a reconciliation of its folder, and the status counts it.
6. **Adaptive budget.** A pure governor maps signals to one of five modes:

   | Mode | When | Workers | Batch | Cache |
   |---|---|---|---|---|
   | Paused | Power Save, paused by the person, critical memory | 0 | none | 4 MiB |
   | Typing | input in the last 750 ms, then settling until 2 s | 1, interactive classes only | 8 files, 1 MiB | 8 MiB |
   | Constrained | serious thermal, on battery, elevated memory, a build, test or debug session running | 1 | 64 files, 4 MiB | 8 MiB |
   | Normal | quiet for 2 s | half the cores, 1 to 4 | 256 files, 16 MiB | 16 MiB |
   | Idle | quiet for 30 s | cores − 1, 1 to 6 | 1,024 files, 32 MiB | 32 MiB |

   Slower modes apply at once; faster ones only after holding for 1 s past the last change (hysteresis), and the quiet windows give the longer waits. Ending the person's own pause applies at once. The governor is consulted only when the coordinator takes more work. Keystrokes reach it as a counter bump, not a message. Platform readings (memory, battery) are taken at most every 5 s and only while work is queued; on Linux from `/proc/meminfo` and `/sys/class/power_supply`; other platforms and thermal pressure report "unknown" until P4H-009, which treats unknown as no constraint.
7. **Never silent.** A reduced budget only slows or defers work; it never skips files. The status names the mode and its reason, and each limit hit (queue, files per root, depth, entries per folder, entries per file, time per file, file size) is reported with examples and marks the index incomplete.
8. **Unsaved buffers overlay at query time.** `IndexReader` runs the indexer on the open document's current text for that file instead of reading its stored entries; nothing unsaved is written to the store.
9. **Bounds and safety.** Indexing reads files only, runs no workspace code, starts no language service, does not follow symlinks, respects exclusions and per-root permissions, and does nothing when no indexer is registered.

## Consequences

- New indexes (P4-005 on) are an `IndexerSpec` and a pure function; scheduling, recovery, limits, status and adaptation come with the coordinator.
- Derived invalidation can over-invalidate: a manifest change re-indexes its whole subtree for the indexers that declare it. This is measured and refined as real indexers arrive.
- Signals other than typing and competing work are platform-dependent and partly unknown; the mapping and constants are advisory and are tuned in P4H-009 with measurements across platforms.
- Filesystem events stay unreliable on network and virtual filesystems; the watcher's rescan path is the remedy.

## Alternatives considered

- **Each indexer schedules itself.** Simple at first, but duplicates walking and watching, and makes fairness and a shared budget impossible.
- **A fixed-size worker pool with OS priorities.** No hysteresis or interaction awareness, and lower thread priority does not exist uniformly on all three platforms.
- **Periodic resource polling.** Rejected by the owner's requirement; event-driven sampling while work is queued gives the same information without idle cost.
