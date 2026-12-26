# P4H-007 — Adaptive editor view lifecycle

**Task identifier:** P4H-007. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P1.

## Objective

Replace the fixed four-view cache with a measured, memory-budgeted lifecycle that improves both memory and tab-switch latency.

## Relevant architectural context

Phase 4H spec 4, approved for profiling and optimisation. 2.5H introduced parking of editor views with a live limit of 4 and proved state survives parking.

## Dependencies and prerequisites

P4H-001.

## Existing implementation to inspect or reuse

Editor view pool, parking and restore code in apps/desktop-web; the `lifecycle` workload; tabsModel.ts; split handling.

## Functional requirements

- Profile memory per live and parked view and the cost of restore by document size.
- Evaluate: memory-budgeted limits, adaptive sizing from available memory, separating cheap document state from rendering state, reusing view instances, incremental reconstruction, lazy restoration of decorations, efficient splits, lower React commit and DOM costs, and predictive preparation only if measurements justify it.
- Implement the options that measure well.

## Architectural and integration requirements

- Caches stay bounded by an explicit budget; no background work for hidden views.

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

- No CodeMirror fork.

## Required automated and manual tests

- The lifecycle workload extended with splits and many tabs.
- State preservation: unsaved changes, undo history, folds, selections, scroll, breakpoints, revisions.
- Memory growth check over repeated switching.

## Measurable acceptance criteria

- Tab-switch p95 and memory after opening 100 documents both improve or hold against the baseline, with data; every preservation test passes.

## Required documentation and ADR updates

- architecture/desktop-web.md.
- performance.md.

## Known risks and limitations

- Memory signals differ by OS; fall back to a fixed budget.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: performance, end-to-end-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-007 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(007): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). Workloads include a 10 000-turn conversation tab, a 200 KiB streaming answer and 20 restored conversation placeholders.

## Amendment 2026-12-16: memory-budgeted document and editor-view lifecycle (owner decision)

The owner approved no fixed tab limit in the native workbench (NF-029) and deferred per-tab resource optimisation to this package. The objective widens from editor views to a memory-budgeted, adaptive lifecycle for documents and editor views:

- Separate logical open tabs from resident editor resources.
- Prioritise active and recently accessed documents.
- Under memory pressure, reclaim the reconstructable rendering, layout, syntax and semantic caches of inactive documents.
- Restore inactive documents and their editor resources lazily when selected.
- Preserve unsaved changes, undo and redo history, selections, caret and scroll positions, folds, pinned state, and the document recovery guarantees.
- Never close user tabs automatically, and never discard document state to meet a memory budget.
- Respect shared document ownership across split views, language services and other subsystems.
- Integrate with progressive session restoration (the native start-up's reopened-tab queue) and with foreground-aware resource scheduling.
- Avoid repeated eviction and reloading through adaptive retention and hysteresis.
- Measure memory reclamation, tab-switch latency, cache churn and total process-tree consumption with 10, 50, 100, 250, 500 and 1,000 tabs, including large documents and mixed-language workspaces.

**Baseline.** These are the NF-029 measurements in `docs/docs/roadmap/native-frontend-acceptance.md` ("Bounds and hidden views"). They come from the native release build at 9a3e7aa, running the `open50` and `open100` workloads on 150-line Rust files. On a VM, PSS grew from 119 MiB to 148 MiB at 50 tabs and to 167 MiB at 100 tabs, about 0.5 MiB a tab, and opening a file took a median of 16 to 17 ms. They are VM figures, not hardware figures.

## Amendment 2026-12-16: Phase 3 039 advisory regressions (owner decision)

The owner accepted the 039 findings as accurately reported, and not as acceptable permanent outcomes. Measured on the development VM, CI builds of `sorite-web` at 2.5H (`4afa07d6`) and at the 039 checkpoint (`2bbe6e47`) showed: startup 16–30% slower to ready (482 → 560 ms for an empty folder, 781 → 1,012 ms for a 10 MB file); main-process idle PSS 104 → 128 MiB, with the WebKit processes unchanged; stripped binary 33.5 → 61.9 MB. Typing was unchanged. Data: `docs/docs/roadmap/data/phase-3-039-ab.json`; method: `docs/docs/roadmap/phase-3-acceptance.md#ab`.

Rules for every package named below:

- Keep both builds as comparable baselines (same profile, workloads, run counts and machine class) and report against them, and also against physical hardware.
- Report executable footprint (file size on disk, stripped and unstripped, per section and per crate) separately from resident memory (PSS, RSS and private memory of each process, idle and after workloads). Never use one as evidence for the other.
- Assessment stays advisory: no numerical gate.

**This package:** attribute the 24 MiB rise in the main process's idle resident memory per subsystem (heap profile at idle after startup, then after the standard workloads). Report it separately from per-tab and per-document memory, which this package already owns.

## Amendment 2026-12-25: agent, skill and capability management

Include P4-035A manager pages in view lifecycle experiments: bounded read models and active-consumer leases, cancellation/reclamation on last close/disable, no startup scan or hidden polling, active run lifecycle independent of view state. Preserve context provenance and normal layout/selection behaviour.

## Amendment 2026-12-26: carried from AG-019 and AW-014 (owner)

Source: /docs/docs/roadmap/agentic-operation-validation.md#ag-019-owner, /docs/docs/roadmap/agentic-workbench-validation.md#aw-014-owner.

- Memory that stays after long conversations and many open tabs.
