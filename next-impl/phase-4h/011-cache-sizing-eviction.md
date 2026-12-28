# P4H-011 — Cache sizing and eviction audit

**Task identifier:** P4H-011. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P1.

## Objective

Inventory every cache and queue, confirm its bound and eviction policy, and size defaults from measurements.

## Relevant architectural context

Owner brief section 7. Bounded caches are an engineering rule; Phase 3 and 4 add many.

## Dependencies and prerequisites

P4H-001.

## Existing implementation to inspect or reuse

All caches in ide-core, ide-vcs, ide-languages, the index store and the frontend.

## Functional requirements

- A table of caches and queues: owner, key, bound, eviction, reclamation trigger, measured occupancy on the workloads.
- Fix unbounded or oversized ones.
- A global memory-pressure response where the OS provides a signal.

## Architectural and integration requirements

- Bounds are constants or settings with documented defaults.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No new caching layers.

## Required automated and manual tests

- Bound tests per cache.
- Reclamation after closing documents, projects and workspaces.

## Measurable acceptance criteria

- No cache lacks a bound and a test.
- Reclamation is shown by measurement.

## Required documentation and ADR updates

- performance.md cache table.

## Known risks and limitations

- Over-tight bounds cost latency; decisions are data-driven.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: performance, unit-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-011 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(011): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: appearance and icon packs

Requested by the owner on 2026-12-11; ADR 0065 accepted with conditions the same day (/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md). Specification /docs/docs/architecture/appearance-packs.md; order of work /docs/docs/roadmap/appearance-packs.md#4-order-of-work-in-the-queues. Register the icon caches (parsed trees 1 MiB, CPU rasters 2 MiB, GPU textures 2 MiB by default; ceilings 4, 8 and 8 MiB; 64 pending jobs) with the cache sizing and eviction policy.

## Amendment 2026-12-17: Phase 3 advisory measurements not yet taken (owner decision, review MV-7)

The owner deferred the outstanding advisory measurements of Phase 3 039 to the Phase 4H packages. This package measures: cache cleanup: what is reclaimed, when, and at what cost. Advisory only, no numerical gate; VM and CI figures are labelled as such. This does not waive the physical-hardware verification, which is deferred to the end of Phase 5 (FINAL-000).

## Amendment 2026-12-20: evaluated-model cache (owner decision at the P4-010 checkpoint)

If evaluated project models (ADR 0104) are cached across restarts, size and evict that cache here, and invalidate it from the inputs each model names.

## Amendment 2026-12-23: optional tooling and launched application monitor

Include P4-037 managed durable tool store/download cache and P4-037A bounded run history and capture storage in the audit. Record actual paths, usage, per-owner bounds, age/quota, active/pinned version leases across windows and user cleanup/repair policy; never evict active installs or external tools, no secret environment persistence, safe migration rollback. Validate cache truncation, history eviction/gaps, final run summary and capture deletion/retention. Distinguish reclaimable archives/cache from durable installed tools.

## From P4H-006 (2026-12-27)

- The index's page cache holds 16 MiB for as long as a folder is open (ADR 0100), also when nobody asks the index anything. redb cannot shrink it. Measure smaller sizes for the time to index and to ask, or opening the store again after a quiet time.
- An icon pack that was chosen and left keeps 4.9 MiB, with its tables and pictures empty.

## From P4H-007

- The window makes three lists again for each picture: test projects, dependency projects and run targets.
- Memory of the agents' and skills' pages after they are closed was not measured.

## From P4H-010 (2026-12-28)

- Embedded regions (amendments of 2026-12-16 to P4H-010): the region sets of the syntax worker, analysis results (64 for a document, 256 in all) and region jobs; that they go when a document closes or an extension is disabled.
- What the resource monitor costs hidden and shown, with several views and compound runs; what a profiler or counter collector adds to the program; what the catalogue of recommended extensions costs (amendments of 2026-12-17 and 2026-12-23 to P4H-010).
