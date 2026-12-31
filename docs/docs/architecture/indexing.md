---
title: Indexing
---

# Indexing

Phase 4 gives Sorite persistent indexes, so that a reopened workspace can find files, symbols and facts at once instead of walking every folder again. This page describes the parts in place so far: the **index store** (P4-003), the **indexing coordinator** that fills and updates indexes (P4-004), the **text index** with the file listings Quick Open reads (P4-005, [Files and search](./files-and-search.md#the-text-index)), and the **symbol index** with provider-exported facts (P4-006, [below](#the-symbol-index)).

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
| No window opened the folders for 60 days | The store is deleted, in the background, the next time any window opens one. It is made again when it is needed. |
| The store reports something | A notification: damaged store replaced, family of another schema discarded, store running in memory, another window writing. |
| The text index is turned off, the person wants space back, or a write failed | The store is trimmed on a worker: it waits up to 10 s for readers, removes the text index if asked to, compacts the file and hands it back. Until then there is no store, so searches read the files. |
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
- **Switching indexers.** Turning an indexer off or on restarts the coordinator. The new one waits for the old one on its own thread, takes those indexers out of the stamps of all files, discards the families involved and so reads every file again. Because the stamps say what is left to do, the work can be interrupted by input, by a full batch or by the end of the session.
- **Cancellation.** Changing the folders stops the coordinator and drops its queue; shutdown waits at most 2 s; a removed folder's queued work is dropped.

### Adaptive budget

The governor picks a mode from what the person and the computer are doing. Slowing down applies at once; speeding up waits until the condition has held (hysteresis), so the budget does not oscillate.

| Mode | When | Work allowed |
|---|---|---|
| Paused | Power Save, paused by the person, critical memory pressure, less than 1 GiB left on the disk (not read on Windows) | Nothing |
| Typing | A key in the last 750 ms, then settling until 2 s | One worker, active and interactive work only, tiny batches |
| Constrained | Serious thermal pressure, on battery, elevated memory pressure, a build, test or debug session running | One worker, small batches |
| Normal | Quiet for 2 s | Half the cores (1 to 4), 256-file batches |
| Idle | Quiet for 30 s | Cores − 1 (1 to 6), 1,024-file batches |

Keystrokes reach the governor as a counter, not a message. Memory and battery are read at most every 5 seconds and only while work is queued (Linux today; other platforms and thermal pressure report "unknown", which imposes no limit). A slower mode never skips work; the status says which mode holds and why. Tuning across platforms is P4H-009.

### Indexing limits

| Limit | Value | When reached |
|---|---|---|
| Queue | 100,000 items | Files are folded into a reconciliation of their folder. |
| Files per root | 500,000 | Further files are not indexed; the index is marked incomplete. Files it holds are still brought up to date. |
| Folder depth | 64 | Deeper folders are skipped; incomplete. |
| Entries per folder | 20,000 | The rest are skipped; incomplete. |
| Size of the store | 2 GiB | The text index only notes further files; every search reads them. |
| Entries per file | 50,000 | The rest are dropped; incomplete. |
| Time per file | 2 s | Reported as slow. |
| File size | per indexer | The file is skipped; incomplete. |
| Commands from the owner thread | 1,024 | The coordinator reconciles everything instead. |

Every limit hit is reported with examples. Symlinks are not followed, exclusions and per-root permissions apply, and indexing runs no workspace code.

## The symbol index

The symbol index lets symbol search answer before any language server runs. It is on by default (`search.symbol_index`, *Symbol index* in Settings, Performance). User guide: [Search Everywhere](../guides/toolbar.md#symbols-before-a-language-server-starts).

```mermaid
flowchart LR
  F[Source file] -->|declaration query| D[Declarations family]
  P[Provider export] -->|checked, with generations| E[Provider facts family]
  D --> L[Lookup worker]
  E --> L
  U[Unsaved buffers] --> L
  L -->|approximate or provider class| M[Merge]
  S[Running language servers] -->|derived| M
  M --> V[Search Everywhere]
```

- **Declarations from syntax.** Each grammar has a declaration query (`ide-languages/queries/declarations/`), data next to the grammar, so a language contribution that names the grammar gets its declarations ([languages](./languages.md#symbol-index)). The indexer stores name, kind, container, place and visibility (only where a modifier states it) per file. It reads the files whose language has such a grammar, up to 1 MiB each, with a 500 ms parse deadline.
- **Lookup off the owner thread.** A query streams the declarations family on a worker, matching names as language servers do (case-insensitive: exact, prefix, substring, then characters in order), and keeps the best 2,000. Open files with unsaved changes are read from their buffers instead. The owner thread only starts the worker and merges its answer.
- **Labelled, then upgraded.** Results from syntax are `Approximate` ([ADR 0099](../adr/0099-semantic-fact-model-and-provider-tiers.md)). When a running server reports the same symbol in the same file within 3 lines, its result replaces the approximate one. Names are compared bare, so csharp-ls's `decimal Pricing.WithVat(decimal net)` matches `WithVat`. A search never starts a server.
- **Provider exports.** A provider that can export declarations and references in bulk stores them in their own family, with its version and the generations they were made under (`indexing::provider_facts`). An export is checked whole (relation per list, symbol and location present, not textual, one provider and generation, at most 200,000 declarations and 1,000,000 references) and replaces the provider's previous one. When the project or provider generation moves, the stored facts are no longer returned, only counted as stale, until the next export. No provider exports facts in this build: the analysis host has no real implementation yet.
- **References by name.** `Ide::request_references_by_name` returns the provider's current references for symbols declared with that name, then whole-word, case-sensitive occurrences of the name labelled `Textual`, using the Find in Files matcher and the text index when it is on. Find References at a position still asks the language server; this lookup is for consumers that start from a name (P4-011 and later). Occurrences are not stored, so the index keeps no copy of a server's reference index.

### Symbol index measurements

Measured on the VM used for development (release build, warm file cache, `crates/ide-core/tests/symbol_index.rs` `measure` test; store size includes the file listing family). Lookups are the time from request to answer on the worker for five fixed queries.

| Corpus | Files with declarations | Declarations | First build | Store | Lookup | Peak process RSS |
|---|---:|---:|---:|---:|---:|---:|
| rust-medium | 98 | 4,771 | 0.46 s | 0.9 MiB | 1.3-2.5 ms | 42 MiB |
| rust-large | 1,376 | 40,502 | 2.4 s | 9.5 MiB | 13-20 ms | 64 MiB |
| polyglot-monorepo | 2,371 | 82,616 | 5.2 s | 26 MiB | 25-30 ms | 83 MiB |
| java-medium | 665 | 17,028 | 1.1 s | 6.5 MiB | 7-10 ms | 49 MiB |
| dotnet-medium | 949 | 14,711 | 1.0 s | 4.9 MiB | 5.5-12 ms | 55 MiB |
| cpp-medium | 638 | 12,647 | 1.7 s | 3.3 MiB | 4-6 ms | 63 MiB |
| python-medium | 77 | 1,756 | 0.14 s | 0.5 MiB | 0.5-1.4 ms | 31 MiB |
| js-medium | 137 | 593 | 0.18 s | 0.2 MiB | 0.2-0.6 ms | 30 MiB |

- The store costs about 200-330 bytes per declaration on disk.
- A lookup streams every declaration (about 0.35 µs each), so its time grows with the workspace. It runs on a worker and a newer query cancels it, but past roughly 500,000 declarations a name-ordered family would be needed (recorded in [limitations](../roadmap/limitations.md)).
- Peak RSS is the whole test process (session, scan, parser and store); no resident in-memory symbol table is kept. The cost of the symbol index alone was not separated.
- Numbers are from one VM, advisory, and not hardware measurements (FINAL-000).

## Recovery

| Problem | Behaviour |
|---|---|
| The process was killed during a write | The last whole batch is kept; the store is checked on the next open. |
| The file is damaged or truncated | Detected by the integrity check on open; the file is replaced with an empty store and a notice. |
| A family's data is damaged in use | That family is discarded alone; its owner rebuilds it. |
| A family's schema changed | That family is discarded alone on first use, with a notice. |
| The disk is full | The batch fails as a whole; earlier commits are kept. The coordinator stops, the text index is removed to make room, and the store is opened again. |
| Another write error | The coordinator stops instead of reading files for nothing; the store is opened again, at most every five minutes. |
| The cache folder is read-only or cannot be locked | The store runs in memory for the session, with a notice, and without a text index. |

## Bounds

| Bound | Value | When reached |
|---|---|---|
| Engine cache per open store | 4 MiB ([why](../roadmap/phase-4h-validation.md#p4h-011-index)) | Older pages are evicted. |
| Batch | 200,000 operations, 64 MiB | The batch is refused (`Limit`). |
| Key / value | 4 KiB / 1 MiB | The operation is refused. |
| Prefix scan | 100,000 entries | The result says more were left. |
| Family name | 64 bytes, lowercase ASCII | Refused. |
| Stores listed | 1,000 | The rest are not listed. |

## Limits

- The symbol index is on by default, so the coordinator runs in every workspace with source files; with it off and the text index off, nothing runs and Quick Open walks the folders.
- Declarations from syntax miss what macros, source generators and preprocessors produce, and their containers are what the syntax shows (an out-of-line C++ method's container is its namespace, not its class).
- Listings skip names that are not UTF-8, so a root with such names lists them only through a walk (search still reads them).
- Battery and memory signals are read on Linux only, and the thermal state nowhere. On Windows and macOS each needs a system call that Sorite may not make yet ([why](../roadmap/phase-4h-validation.md#p4h-009-signals)); the budget there follows input, other work and the person's switches.
- A store file can hold free pages, up to half as much as what is used. When a store of 16 MiB or more has more than that, the next session gives them back while it opens the file, before anyone reads (P4H-009).
- On Linux a closed store's memory is reused by the process, but the resident size does not drop at once (the allocator keeps the pages).
- A second window on the same workspace cannot index until the first closes.
