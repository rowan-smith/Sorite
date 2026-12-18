---
title: Indexing
---

# Indexing

Phase 4 gives Sorite persistent indexes, so that a reopened workspace can find files, symbols and facts at once instead of walking every folder again. This page describes the parts in place so far: the **index store** (P4-003). How indexes are filled and kept current (P4-004 to P4-006) is added here as those packages land.

Design: proposed [ADR 0100](../adr/0100-index-store-engine-and-layout.md). Facts an index holds follow [ADR 0099](../adr/0099-semantic-fact-model-and-provider-tiers.md).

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

- Indexing itself is not built yet; nothing in the product opens the store until P4-004.
- Store files are larger than they need to be until compacted; when to compact is decided with the first index (P4-004).
- On Linux a closed store's memory is reused by the process, but the resident size does not drop at once (the allocator keeps the pages).
- A second window on the same workspace cannot index until the first closes.
