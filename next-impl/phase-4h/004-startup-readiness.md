# P4H-004 — Startup, time to usable editor and semantic readiness

**Task identifier:** P4H-004. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P1.

## Objective

Find and remove avoidable startup cost with the full Phase 4 feature set present, measuring first frame, usable editor and semantic readiness separately.

## Relevant architectural context

Owner brief section 7. 2.5H measured warm start and its breakdown; the 010 checkpoint saw about 50 ms added after the page script.

## Dependencies and prerequisites

P4H-001.

## Existing implementation to inspect or reuse

startup_breakdown.py; src-tauri setup; frontend bundle and lazy modules; store opening; session restore (P4-010).

## Functional requirements

- A current breakdown by stage for cold and warm start on each workload size.
- Audit that no index store, toolchain discovery, language service, extension or hidden view is initialised before it is needed.
- Fixes for the measured top contributors, each with before and after numbers and regression tests for laziness.
- Time to semantic readiness reported per language with the server's share shown separately.

## Architectural and integration requirements

- No artificial splash delay; no deferral that makes the first interaction slower.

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

- No allocator or binary-size work (separate packages).

## Required automated and manual tests

- Laziness assertions (counters for bridge calls, processes and opened stores at idle start).
- Before and after runs.

## Measurable acceptance criteria

- Each adopted change shows an improvement larger than measured noise.
- Idle start opens no store and spawns no tool process, enforced by a deterministic test.

## Required documentation and ADR updates

- performance.md.
- architecture/lazy-loading.md.

## Known risks and limitations

- WebView process creation dominates and is outside Sorite's control on some platforms.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: performance, rust-engineering.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-004 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(004): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-16: preview start-up (owner, NF-027 checkpoint)

Opening a Markdown preview in the native workbench starts an isolated host each time (about 1.1 to 1.5 s per open on CI runners for Windows and macOS, about 300 ms on a Linux VM; ADR 0084). Optimising that open is a follow-up of this package. **No permanently warm preview processes** (ADR 0044 rule 5): any gain must come from a faster cold start of the host and its engine, not from keeping one running.

## Amendment 2026-12-16: Phase 3 039 advisory regressions (owner decision)

The owner accepted the 039 findings as accurately reported, and not as acceptable permanent outcomes. Measured on the development VM, CI builds of `sorite-web` at 2.5H (`4afa07d6`) and at the 039 checkpoint (`2bbe6e47`) showed: startup 16–30% slower to ready (482 → 560 ms for an empty folder, 781 → 1,012 ms for a 10 MB file); main-process idle PSS 104 → 128 MiB, with the WebKit processes unchanged; stripped binary 33.5 → 61.9 MB. Typing was unchanged. Data: `docs/docs/roadmap/data/phase-3-039-ab.json`; method: `docs/docs/roadmap/phase-3-acceptance.md#ab`.

Rules for every package named below:

- Keep both builds as comparable baselines (same profile, workloads, run counts and machine class) and report against them, and also against physical hardware.
- Report executable footprint (file size on disk, stripped and unstripped, per section and per crate) separately from resident memory (PSS, RSS and private memory of each process, idle and after workloads). Never use one as evidence for the other.
- Assessment stays advisory: no numerical gate.

**This package:** attribute the startup regression per stage and per subsystem: core construction, registries, bundled extensions (13 at 039), schemas, language analysers, session restore and the WebView bridge. Do this for the WebView build and for the native workbench (warm first frame 96–104 ms at 039, same VM). Each saving is claimed only with before and after measurements on the same baselines.

## Amendment 2026-12-17: Phase 3 advisory measurements not yet taken (owner decision, review MV-7)

The owner deferred the outstanding advisory measurements of Phase 3 039 to the Phase 4H packages. This package measures: cold start with the page cache dropped (separately from warm start), and the cost of activating all six language ecosystems in one workspace. Advisory only, no numerical gate; VM and CI figures are labelled as such. This does not waive the physical-hardware verification, which is deferred to the end of Phase 5 (FINAL-000).

## Amendment 2026-12-23: contextual extension profiles and recommendations

Measure first frame, first edit and recommendation readiness separately on cold/warm startup, cached/uncached project facts and polyglot workspaces. Catalogue loading and matching never block first interaction; compare panel open and first-use latency. Record advisory results.

## Amendment (P4-027 checkpoint, 2026-12-23)

- A rename run as soon as rust-analyzer reported "running" proposed 1 change in 1 file; after indexing the same rename proposed 3 changes in 2 files, and nothing warned that the first answer was incomplete (screenshots review). Semantic operations during server indexing must be marked incomplete or wait for readiness, per server; add a regression test with a fake server that answers partially while indexing.

Owner, 2026-12-23: the immediate correctness protection (process versus semantic readiness, refusal or verified scope, regression tests) is done in Phase 4 before further feature packages (ledger #p4-027-checkpoint-acceptance); this package keeps the broader readiness optimisation.

## Amendment 2026-12-23: semantic readiness residuals (owner decision at the P4-034 checkpoint)

ADR 0111 is accepted in direction; the P4-034 readiness correction closed the first-load gaps for clangd, typescript-language-server and Pyright (/docs/docs/roadmap/phase-4-validation.md#p4-034-readiness). Remaining:

- A second compile database (clangd) or tsconfig project (TypeScript) opened later in a running server: between opening its first file and the server reporting that load, the server counts as ready. Find a per-project signal or refuse plans that touch a project whose load was not observed; test with two compile databases and two tsconfig projects.
- Readiness for manifest-declared servers (they stay refused) and for navigation results, which are not yet labelled while a server loads.
- Keep epoch and generation checks. No arbitrary delays, globally raised timeouts or assumptions from the absence of progress notifications.

## Amendment 2026-12-25: EM-016 follow-up

Use the EM-016 matched startup regression as a named workload: median first interface 67 to 92 ms and first presented frame 96 to 123 ms. Separate executable/page-cache effects, native renderer/driver setup, document/project/index work and activation. Trace cold and warm first usable/editor/semantic-ready separately, on comparable builds and renderers. Optimise the demonstrated critical path, not useful features; verify input responsiveness and semantic readiness unchanged.

## Measured by P4H-001 (2026-12-27)

Ledger: /docs/docs/roadmap/phase-4h-validation.md#p4h-001. Workloads: tools/perf/workloads.toml.

- Opening a new session and folder takes 7.0 ms against 4.8 ms at DS-008, in every round. Likely, not shown: the descriptions of the bundled extensions (79 KB of TOML, 962 lines more) are parsed again for every session.
- The start of the pretend language server went from 9.8 to 30 ms since Phase 3, and switching the folder from 7.0 to 13.6 ms.
