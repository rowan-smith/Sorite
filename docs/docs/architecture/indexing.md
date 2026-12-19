---
title: Indexing
---

# Indexing

Phase 4 gives Sorite persistent indexes, so that a reopened workspace can find files, symbols and facts at once instead of walking every folder again. This page describes the parts in place so far: the **index store** (P4-003), the **indexing coordinator** that fills and updates indexes (P4-004), and the opt-in **text index** with the file listings Quick Open reads (P4-005, [Files and search](./files-and-search.md#the-text-index-opt-in)). P4-006 adds the next index.

Design: proposed [ADR 0100](../adr/0100-index-store-engine-and-layout.md) (store) and [ADR 0101](../adr/0101-indexing-coordinator-and-adaptive-budget.md) (coordinator). Facts an index holds follow [ADR 0099](../adr/0099-semantic-fact-model-and-provider-tiers.md).

## The index store

```mermaid
flowchart LR
  W[Workspace roots] -->|hash of paths| L[Store folder in the user cache]
  I[Index owners] -->|batches| S[(index.redb)]
  S -->|snapshots| Q[Queries]
  C[Invalidate Caches] -->|delete after confirming| L
  O[Other window] -.->|reads only| S
```

- **Where.** One store per workspace (its set of root folders), in the user's cache folder: `~/.cache/sorite/index/` (Linux), `~/Library/Caches/sorite/index/` (macOS), `%LOCALAPPDATA%\sorite\index\` (Windows), or `cache/index/` inside a chosen `SORITE_CONFIG_DIR`. The folder name is a hash of the root paths. Nothing is ever written inside the workspace. The folder is owner-only on Unix.
- **What.** Named **families**, one per index kind, each with its own schema version. Keys and values are bytes; the owner of a family decides their format.
- **Writes** are atomic batches, bounded in operations and bytes. **Reads** are snapshots of one commit, so a query never sees half a batch.
- **One writer.** The first window on a workspace writes; another window on the same workspace reads the store read-only and sees the writer's commits.

The crate is `ide-index-store`. Only it names the engine (redb); index owners use its `FamilyStore` and `FamilySnapshot` traits.

## Lifecycle in the core

The `index_store` subsystem in `ide-core` owns the workspace's store.

| Moment | What happens |
|---|---|
| A workspace opens | One check whether the store file exists. Nothing is opened. |
| An index first needs it | `Ide::request_index_store` opens it on a worker thread; `Ide::index_store` returns it once open. |
| The folders change or the window closes | The store is dropped, which closes it cleanly and frees its cache. |
| The store reports something | A notification: damaged store replaced, family of another schema discarded, store running in memory, another window writing. |
| Invalidate Caches | After a confirmation, the store folder is deleted on a worker thread; a notification shows progress and the space freed. |

Only one open or clear runs at a time. The session owner thread only takes results.

## The indexing coordinator

```mermaid
flowchart LR
  O[Session owner thread] -->|commands: changed files, focus, rescan| C[Coordinator thread]
  W[Watcher] --> O
  G[Governor] -->|mode and budget| C
  C -->|reconcile folders, read files| X[Indexers]
  X -->|entries| B[Batch]
  B -->|outputs, then stamps| S[(Index store)]
  C -->|status| O
```

One coordinator per session runs on its own thread. It starts only when an indexer is registered, a folder is open and the store is open, so a session with no indexes pays nothing.

- **Indexers declare their inputs.** Each gives the file extensions it reads, the manifest names that affect it, a size limit and an output family, plus a pure function from a file's bytes to entries. The coordinator works out what to read and what to redo.
- **Reconciliation, not rescans.** Initial indexing, a watcher overflow and a manifest change all reconcile folders: list once, compare with the stored listing and file stamps (size, modification time, indexer schemas), and queue only what changed. Watcher events queue single files. Nothing rescans on a timer.
- **Checkpoints.** Outputs and stamps are committed together, outputs first. A killed session resumes from the last batch without reading unchanged files again.
- **Priorities.** Active document, visible documents, open projects, dependencies, interactive queries, then background. A class that has waited through 8 picks of others goes next, so nothing starves.
- **Unsaved buffers.** Queries through `IndexReader` use the open document's current text for that file; unsaved text is never stored.
- **Inverted indexes (P4-005).** An indexer may declare a postings family. Its entries are then terms: the coordinator keeps a forward entry per file (its slot and terms) and updates the postings by the difference when the file changes. Postings are written before forward entries and stamps, so a crash never leaves a stamp that vouches for missing postings. An overflowing file gets the term *all*, so it matches every query rather than none.
- **Racy stamps.** A file modified within 2 s of being indexed gets a racy stamp. Queries do not trust it. After the window the coordinator reads the file once more and clears the mark if the bytes hash the same, without running the indexers (one timed wake, no polling).
- **Complete listings.** When the queue drains and no folder limit left a listing out since the last full rescan, the coordinator marks each root's listings complete. Quick Open then reads them instead of walking. A change to an ignore file reconciles every root again.
- **Switching indexers.** Turning an indexer off or on restarts the coordinator. The new one waits for the old one on its own thread, discards the families involved and forces those indexers to read every file again.
- **Cancellation.** Changing the folders stops the coordinator and drops its queue; shutdown waits at most 2 s; a removed folder's queued work is dropped.

### Adaptive budget

The governor picks a mode from what the person and the computer are doing. Slowing down applies at once; speeding up waits until the condition has held (hysteresis), so the budget does not oscillate.

| Mode | When | Work allowed |
|---|---|---|
| Paused | Power Save, paused by the person, critical memory pressure | Nothing |
| Typing | A key in the last 750 ms, then settling until 2 s | One worker, active and interactive work only, tiny batches |
| Constrained | Serious thermal pressure, on battery, elevated memory pressure, a build, test or debug session running | One worker, small batches |
| Normal | Quiet for 2 s | Half the cores (1 to 4), 256-file batches |
| Idle | Quiet for 30 s | Cores − 1 (1 to 6), 1,024-file batches |

Keystrokes reach the governor as a counter, not a message. Memory and battery are read at most every 5 seconds and only while work is queued (Linux today; other platforms and thermal pressure report "unknown", which imposes no limit). A slower mode never skips work; the status says which mode holds and why. Tuning across platforms is P4H-009.

### Indexing limits

| Limit | Value | When reached |
|---|---|---|
| Queue | 100,000 items | Files are folded into a reconciliation of their folder. |
| Files per root | 500,000 | Further files are not indexed; the index is marked incomplete. |
| Folder depth | 64 | Deeper folders are skipped; incomplete. |
| Entries per folder | 20,000 | The rest are skipped; incomplete. |
| Entries per file | 50,000 | The rest are dropped; incomplete. |
| Time per file | 2 s | Reported as slow. |
| File size | per indexer | The file is skipped; incomplete. |
| Commands from the owner thread | 1,024 | The coordinator reconciles everything instead. |

Every limit hit is reported with examples. Symlinks are not followed, exclusions and per-root permissions apply, and indexing runs no workspace code.

## Recovery

| Problem | Behaviour |
|---|---|
| The process was killed during a write | The last whole batch is kept; the store is checked on the next open. |
| The file is damaged or truncated | Detected by the integrity check on open; the file is replaced with an empty store and a notice. |
| A family's data is damaged in use | That family is discarded alone; its owner rebuilds it. |
| A family's schema changed | That family is discarded alone on first use, with a notice. |
| The disk is full | The batch fails as a whole; earlier commits are kept. |
| The cache folder is read-only or cannot be locked | The store runs in memory for the session, with a notice. |

## Bounds

| Bound | Value | When reached |
|---|---|---|
| Engine cache per open store | 16 MiB | Older pages are evicted. |
| Batch | 200,000 operations, 64 MiB | The batch is refused (`Limit`). |
| Key / value | 4 KiB / 1 MiB | The operation is refused. |
| Prefix scan | 100,000 entries | The result says more were left. |
| Family name | 64 bytes, lowercase ASCII | Refused. |
| Stores listed | 1,000 | The rest are not listed. |

## Limits

- The only index so far is the opt-in text index, so by default the coordinator does not run in the product and Quick Open walks the folders.
- Listings skip names that are not UTF-8, so a root with such names lists them only through a walk (search still reads them).
- Battery, memory and thermal signals are read on Linux only; elsewhere they are unknown until P4H-009.
- Store files are larger than they need to be until compacted. With the text index, the largest corpus entry's file was 2.5 times its live entries (P4-005); compaction is tracked for P4H-009.
- On Linux a closed store's memory is reused by the process, but the resident size does not drop at once (the allocator keeps the pages).
- A second window on the same workspace cannot index until the first closes.
