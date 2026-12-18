# P4-003 — Persistent index store, schema versioning and corruption recovery

**Task identifier:** P4-003. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P0.

## Objective

Choose and integrate a persistent, workspace-specific store for indexes, with schema versions, migration, bounded memory and safe recovery from interruption or corruption.

## Relevant architectural context

Phase 4 spec 3.1, 3.3 and 3.4. There is no search index today (Find in Files scans; workspace symbols need a running server). The store choice must rest on measured workloads, not preference.

## Dependencies and prerequisites

P4-002.

## Existing implementation to inspect or reuse

ide-core history.rs and recovery storage (private per-user stores, locks); exclusions.rs; watch.rs; deny.toml; docs/docs/development/dependencies.md.

## Functional requirements

- An evaluation of at least three approaches on the corpus (for example an embedded transactional key-value store, SQLite, and purpose-built memory-mapped segment files) for write throughput, query latency, resident memory, file size, crash safety, licence and maintenance; the losing options and numbers are recorded.
- A store API: named index families with independent schema versions, batched writes, snapshot reads, lazy opening per family, size accounting.
- Location under the user cache directory keyed by workspace identity; never inside the workspace.
- Open-time validation; a corrupt or version-mismatched family is discarded and rebuilt alone, with a visible notice.
- Manual actions: show size, invalidate, rebuild, delete per workspace.
- A multi-window policy: one writer, other windows read or wait.

## Architectural and integration requirements

- New code sits behind a small trait so the engine can be replaced; one engine only is shipped.
- The store never holds document text of unsaved buffers.
- Opening the store is not on the startup path.

## Performance and resource requirements

- Memory for store caches is a configured budget with a default justified by measurement.
- Record cold open, batched write and point and prefix query times on small, medium and large corpus entries.
- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Index files are private user data: owner-only permissions, excluded from AI context, removed by the clear action.
- The content of files excluded for privacy is never indexed.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No indexing logic (P4-004 onward).
- No remote or shared indexes.

## Required automated and manual tests

- Crash injection during batched writes then reopen.
- Corrupt and truncated files; wrong schema version; full disk; read-only cache directory.
- Two processes on one store.
- Fuzz the on-disk reader if a custom format is chosen.

## Measurable acceptance criteria

- After a kill at any point the store reopens consistent or rebuilds the affected family without user action.
- The evaluation table and the raw data are in the ledger.
- Closing a workspace releases the store's memory, shown by a measurement.

## Required documentation and ADR updates

- Proposed ADR: index store engine and layout.
- docs/docs/architecture/indexing.md (new).
- dependencies.md.

## Known risks and limitations

- An engine dependency adds unsafe code or C; weigh it in the ADR.
- Network home directories make memory mapping and locking unreliable; detect and fall back to a non-persistent mode.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: architecture, rust-engineering, performance, fuzz-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-003 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(003): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: "Invalidate caches" in the application menu (U5).** The entry becomes real here: it clears and rebuilds the index store after a confirmation, reports progress through the notification service, and appears only when the store exists.

## Amendment 2026-12-18: P4-001 reconciliation

Nothing is persisted today: the quick-open file list and search walk are in memory per session (Phase 3 003, ADR 0031). Compare candidate stores on the P4-001 corpus and baseline (`tools/perf/corpus.py`, ledger section P4-001) before choosing.
