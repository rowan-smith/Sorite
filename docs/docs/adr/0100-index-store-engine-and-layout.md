# 0100: Index store engine and layout

- Status: Accepted 2026-12-19 (owner, P4-006 checkpoint). Proposed (P4-003, 2026-12-18).
- Date: 2026-12-18
- Builds on: [0054](./0054-subsystem-ownership.md) (subsystems), [0064](./0064-unsafe-rust-exception-policy.md) (unsafe code), [0099](./0099-semantic-fact-model-and-provider-tiers.md) (facts an index will hold)

## Context

Phase 4 adds indexes (file names, symbols, facts) that must survive restarts, so that a reopened workspace is useful at once. Nothing is persisted today: quick open and Find in Files walk the folders each session. The store has to be fast on point and prefix lookups, crash-safe, bounded in memory, private to the user, safe with several windows, and replaceable. P4-003 asked for a measured choice among at least three approaches on the P4-001 corpus.

## Decision

1. **Engine: redb 5** (pure Rust, MIT OR Apache-2.0), in a new leaf crate `ide-index-store`. No other crate names the engine; owners use the engine-neutral `FamilyStore` and `FamilySnapshot` traits, so a later engine replaces one crate.
2. **One store per workspace**, at `<cache>/index/<hash>/index.redb`, where `<cache>` is the platform cache folder + `sorite` (or `cache/` inside a chosen configuration folder) and `<hash>` is SHA-256 of the sorted root paths (first 12 bytes, hex). Never inside the workspace. Folder 0700, file 0600 on Unix. A `roots.txt` beside it names the folders for listing.
3. **Families.** Each index kind is a family (`family.<name>` table) with its own schema version in a metadata table. A family of another version, or one found damaged, is discarded alone and reported; its owner rebuilds it. The whole file has a layout version; another layout replaces the file.
4. **Batches and snapshots.** Writes are atomic batches (at most 200,000 operations and 64 MiB; keys 4 KiB; values 1 MiB). Reads are snapshots of one commit; prefix scans return at most 100,000 entries and say whether more were left.
5. **One writer per store.** The first process opens it as writer; another window opens it read-only and follows the writer's commits (`Mode::Reader`). Clearing or deleting is refused while another process holds it.
6. **Never fatal.** The integrity check runs on every open (a plain open of an altered file can panic inside the engine); engine panics during use become `Damaged` and reset the family. A folder that cannot be used (read-only, no byte-range locks, as on some network file systems) runs the store in memory for the session, with a notice.
7. **Off the startup path.** Opening a workspace checks only whether the store file exists. The store opens on a worker thread when an index first asks; the session owner thread only takes results. Closing the workspace drops the store.
8. **Memory budget** (changed to 4 MiB on 2026-12-29, see [P4H-011](../roadmap/phase-4h-validation.md#p4h-011-index)): a 16 MiB engine cache per open store (the default), justified by the measurements below: lookups stayed near 1 µs on every corpus entry with it, and each open store cost about 17 MiB of resident memory on a 1-million-key store.
9. **Invalidate Caches** (application menu, shown only when the store exists) deletes the workspace's store after a confirmation, with progress and the outcome in a notification.

## Evaluation

Same workload for every engine: file records plus identifier postings, 500 files per batch, run on the P4-001 corpus (Linux VM, 4 cores, release build). Full data: `docs/docs/roadmap/data/phase-4-003-store-eval.jsonl`; method and table in the [validation ledger](../roadmap/phase-4-validation.md#p4-003).

| Polyglot monorepo (5,291 files, 1.18 M keys) | redb | SQLite (bundled) | Segment files |
|---|---|---|---|
| Build | 2.8 s | 2.4 s | 0.9 s |
| Store size | 136 MiB (42.5 MiB compacted) | 44.8 MiB | 46.9 MiB |
| Open | 11.4 ms | 4.4 ms | 775 ms |
| Point lookup p50 / p95 | 1.3 / 2.4 µs | 2.0 / 3.0 µs | 0.7 / 1.3 µs |
| Prefix scan p95 | 8.3 µs | 8.3 µs | 9.4 µs |
| Resident memory after queries | +0.8 MiB | +2.0 MiB | +38.4 MiB |
| Killed writer, 30 rounds | 30 consistent | 30 consistent | 30 consistent |

- **SQLite** was close on speed and smaller on disk, but brings C code and a C toolchain on every platform, and its single-writer story needs WAL and busy handling of our own.
- **Segment files** built fastest, but keep the key index in memory (28 to 38 MiB on the two largest entries), open slowly, and would be several thousand lines of our own format and recovery code to fuzz and maintain.
- **redb** had the lowest memory and fastest lookups, a single-writer multi-reader mode built in, atomic commits and checksums, and no C. Its cost is file size before compaction.

## Alternatives considered

- **LMDB (heed) or RocksDB.** C or C++ dependencies with platform build costs; memory mapping is unreliable on network home folders. Not measured further.
- **A store per family (one file each).** Simpler reset, but more files, more locks and no atomic commit across families.
- **Inside the workspace (`.sorite/`).** Rejected: indexes are private user data and must never be committed, shared or read by tools in the workspace.

## Consequences

- The workspace gains one pure-Rust dependency with about 40 internal `unsafe` blocks (file range locks, an optimised file backend, hashing); it is used unmodified and our crate stays `unsafe`-free. Its own fuzzing and crash tests are upstream; ours cover crash injection, corruption, truncation, full disks, read-only folders and two processes.
- Store files are about three times larger than SQLite's until compacted. An index owner should compact after a full rebuild (P4-004 decides when); compaction took 0.5 s on the largest entry.
- Closing a store gives its memory back to the allocator (closed stores never accumulate in the measurement), but glibc keeps the pages for reuse, so a process's resident size does not fall at once. Returning pages to the system would need the reviewed `malloc_trim` exception ([ADR 0064](./0064-unsafe-rust-exception-policy.md)); not proposed here.
- Several windows on one workspace share one store; only the first writes. A second window waits for the first to close before it can index.
