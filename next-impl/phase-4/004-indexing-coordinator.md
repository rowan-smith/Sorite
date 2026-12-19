# P4-004 — Indexing coordinator: scheduling, invalidation, recovery and status

**Task identifier:** P4-004. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P0.

## Objective

Run all indexing through one coordinator that prioritises interactive work, updates incrementally from edits and filesystem events, survives interruption, and reports progress.

## Relevant architectural context

Phase 4 spec 3.1 and 3.4. The shared watcher (ADR 0031), exclusions service and worker pools exist; background.rs has a scan pool. Indexers for files, text, symbols, projects, dependencies and tests (later packages) all plug in here.

## Dependencies and prerequisites

P4-003.

## Existing implementation to inspect or reuse

ide-core background.rs, watch.rs, exclusions.rs, roots.rs; revision and generation handling (ADR 0014); resource monitor from Phase 3 030.

## Functional requirements

- Indexer registration: each indexer declares its inputs (file kinds, project metadata, dependencies) and outputs (index family) so invalidation is derived, not hand-written.
- Initial indexing with resumable checkpoints; incremental updates for create, delete, modify and rename; dependency-aware invalidation when a manifest, lockfile, toolchain or configuration changes.
- Priorities: active document, visible documents, open projects, interactive queries, then background; background work yields at once to input.
- Cancellation on root removal, trust change and shutdown.
- Limits for file size, file count, depth, time per file and total work per indexer, with an "index incomplete" state instead of silent truncation.
- Progress and status events, pause and resume, and integration with the resource monitor.
- Unsaved buffers overlay the persisted index at query time.

## Architectural and integration requirements

- One coordinator per session on worker threads; it never blocks the owner thread.
- Indexers are pure with respect to their inputs, so results are reproducible and testable.
- Events are coalesced; there is no periodic rescan.

## Performance and resource requirements

- Worker count is bounded and adapts to available cores and to battery or low-memory signals where the OS exposes them.
- Record indexing throughput, incremental latency and typing latency during indexing on the corpus.
- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Indexing runs no workspace code and starts no language service.
- Symlinks and junctions are not followed out of a root.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No concrete index beyond a trivial test indexer.

## Required automated and manual tests

- Deterministic scheduler tests with a virtual clock.
- Rename storms, watcher overflow and rescan.
- Kill and resume.
- Root removed mid-run.
- Concurrency tests with the loom-style or stress harness the concurrency-testing skill prescribes.

## Measurable acceptance criteria

- Typing p95 during initial indexing of the medium corpus entry stays within the advisory budget recorded by P4-001, or the difference is explained.
- After interruption, indexing resumes without redoing completed checkpoints.
- Every limit that is hit is visible to the user.

## Required documentation and ADR updates

- architecture/indexing.md.
- Proposed ADR: coordinator and invalidation model.

## Known risks and limitations

- Derived invalidation can over-invalidate; measure and refine.
- Filesystem events are unreliable on network and virtual filesystems.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: concurrency-testing, rust-engineering, performance.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-004 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(004): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: indexing and analysis state in the status bar (U17); Power Save Mode in the application menu (U5).** The status item shows what the coordinator is actually doing and nothing when idle. Power Save Mode becomes real here: it pauses background indexing and analysis through the coordinator, is a registered toggle, and the status bar shows it while active. Long indexing reports progress through the notification service without transient interruptions.

## Amendment 2026-12-18: P4-001 reconciliation

Phase 3 provides the bounded background pool and scan limits (`ide-core` `background.rs`), the watcher with overflow handling (003) and per-service idle unloading (030). The P4-001 baseline found 160 ms of idle CPU per 10 s on the polyglot corpus entry (Apache Arrow) in a restricted session; find its cause here, since the coordinator must add no idle cost.

## Amendment 2026-12-19: adaptive, resource-aware indexing (owner)

The owner made adaptive, resource-aware indexing a standing architectural requirement (2026-12-19, thread "Implement Sorite Phase 4"). P4-004 establishes the architecture; comprehensive measurement and tuning happen in P4H-009.

- The indexing coordinator adjusts scheduling, concurrency, batching and cache budgets to available CPU, memory pressure, user interaction, battery state, thermal pressure where the platform reports it, and competing development workloads.
- Priority order: active documents, relevant projects, dependencies, interactive queries. Background throughput rises when idle and falls during latency-sensitive interaction.
- Bounded scheduling, backpressure, hysteresis and fairness guarantees: no resource oscillation and no indefinite starvation of any queue.
- Coordinate resource use with language services, builds, testing and debugging where observable and controllable.
- Semantic correctness, freshness guarantees, cancellation and progressive intelligence are preserved. Adaptation never silently compromises completeness or correctness: a reduced or deferred result says so.
- No constant resource polling (sample on events and coarse timers only while work is queued) and no unnecessary complexity. Record the design in an ADR (proposed) with the P4-004 delivery.
