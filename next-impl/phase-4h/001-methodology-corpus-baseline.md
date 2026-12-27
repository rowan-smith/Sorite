# P4H-001 — Benchmark methodology, workloads and post-Phase 4 baseline

**Task identifier:** P4H-001. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P0.

## Objective

Fix the method, workloads and environment records for all Phase 4H measurements, and capture the baseline of the post-Phase 4 build before anything is optimised.

## Relevant architectural context

Phase 4H spec 8, 10 and 11. The 2.5H suite (compare.py, idle_cpu.py, memory_cycles.py, startup_breakdown.py, native_bench.py, tools/perf) and its raw data are the reference; the Phase 4 corpus and runner add real repositories. All existing numbers come from a software-rendered VM.

## Dependencies and prerequisites

Phase 4 accepted by the owner (P4-043).

## Existing implementation to inspect or reuse

docs/docs/roadmap/phase-2-5h.md and data; docs/docs/development/benchmarking.md and native-benchmarks.md; apps/desktop-web/scripts; tools/perf; dogfooding corpus.

## Functional requirements

- Workload definitions for every item in spec section 8: large monorepository, polyglot workspace, large .NET solution, Java and Gradle, JS/TS dependency trees, Rust workspace, C and C++ project, initial and incremental indexing, solution-wide navigation and refactoring, concurrent language services, package operations, Git on large histories, decompilation, predictive debugging, AI streaming against the local fixture, multiple windows and splits, large-document editing, extended active and idle sessions.
- Metrics: cold and warm startup, time to usable editor, time to semantic readiness, process-tree memory (PSS or platform equivalent, peak and retained), idle and active CPU, input latency p50, p95, p99 and maximum, frame pacing where measurable, indexing throughput, incremental latency, navigation and refactoring latency, reclamation after close.
- Attribution that separates the IDE's own processes from external toolchain processes.
- A result schema recording commit, build profile, OS, hardware, renderer, configuration and raw samples.
- The baseline run on the development VM, stored as raw data.

## Architectural and integration requirements

- Extend the existing scripts and runner; one harness.
- Benchmark-only code paths are lazy-loaded and absent from normal sessions.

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

- No optimisation.

## Required automated and manual tests

- Harness self-tests on tiny fixtures in the fast tier.
- Repeatability check: run-to-run variation recorded per metric.

## Measurable acceptance criteria

- Every workload has a script, a fixture pin and at least one recorded baseline run, or a stated reason it could not run.
- Variation is quantified so later differences can be judged.

## Required documentation and ADR updates

- development/benchmarking.md.
- New ledger docs/docs/roadmap/phase-4h-validation.md.
- performance.md baseline section.

## Known risks and limitations

- VM noise hides small effects; use paired runs and report distributions.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: performance, ci-cd.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-001 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(001): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The baseline includes the U20 measures of the unified UI (cold and warm start, idle memory, total memory with subprocesses, typing latency, panel switching, large-workspace navigation, search responsiveness, CPU idle and while indexing) and is compared with the UI-001 baseline and the checkpoints after it.

## Amendment 2026-12-16: Phase 3 039 advisory regressions (owner decision)

The owner accepted the 039 findings as accurately reported, and not as acceptable permanent outcomes. Measured on the development VM, CI builds of `sorite-web` at 2.5H (`4afa07d6`) and at the 039 checkpoint (`2bbe6e47`) showed: startup 16–30% slower to ready (482 → 560 ms for an empty folder, 781 → 1,012 ms for a 10 MB file); main-process idle PSS 104 → 128 MiB, with the WebKit processes unchanged; stripped binary 33.5 → 61.9 MB. Typing was unchanged. Data: `docs/docs/roadmap/data/phase-3-039-ab.json`; method: `docs/docs/roadmap/phase-3-acceptance.md#ab`.

Rules for every package named below:

- Keep both builds as comparable baselines (same profile, workloads, run counts and machine class) and report against them, and also against physical hardware.
- Report executable footprint (file size on disk, stripped and unstripped, per section and per crate) separately from resident memory (PSS, RSS and private memory of each process, idle and after workloads). Never use one as evidence for the other.
- Assessment stays advisory: no numerical gate.

**This package:** carry the two 039 builds and the `compare.py` workloads into the benchmark corpus as named baselines, with their conditions. Add a cold run (page cache dropped) and physical-hardware runs on Linux, Windows and macOS.

## Amendment 2026-12-17: Phase 3 advisory measurements not yet taken (owner decision, review MV-7)

The owner deferred the outstanding advisory measurements of Phase 3 039 to the Phase 4H packages. This package measures: a 2.5H-comparable baseline for the native workbench, and at least 10 interleaved runs per workload for any before/after comparison (review AD-1). Advisory only, no numerical gate; VM and CI figures are labelled as such. This does not waive the physical-hardware verification, which is deferred to the end of Phase 5 (FINAL-000).

## Amendment (P4-027 checkpoint, 2026-12-23)

- Idle PSS rose about 6 MiB between AG-001 (aa3c4b6, 151.6 to 152.6 MiB) and P4-022 (ab353cf, 157.5 to 162.2 MiB), measured on one development VM image (ledger #p4-027-checkpoint-measurements). Bisect it on one machine image, attribute it by budget scope, and fix or record it in the baseline. Re-measure every earlier figure on the baseline machine: the same code measured 129 MiB on an earlier VM image.

Owner, 2026-12-23: bisect the ~6 MiB with identical machine images, builds, workloads and measurement conditions, and attribute it before attempting optimisation. Do not remove useful functionality to recover a small amount of memory; distinguish legitimate feature costs from unnecessary retention, duplication and regressions.

## Amendment 2026-12-24: memory attribution carried from EM-013 (owner)

EM-015 starts the attribution of the memory increase measured at EM-013 (core +12 to 17 MiB, app idle +46 MiB since EM-006; ledger extension-management-validation.md#em-013-owner). This package carries the same breakdown into the post-Phase 4 baseline. That breakdown covers rendering and presentation, documents, indexes, project and framework intelligence, extensions, AI, allocator retention, external processes, and environment. It keeps retained memory, temporary peaks and shared memory apart.

EM-015 results (ledger extension-management-validation.md#em-015-memory): on one machine the app grew about 30 MiB since EM-006, not 46, mostly the resident program file and native rendering. The core grew about 17 MiB, mostly freed memory held in glibc's arenas. Still to do here, in order of expected effect: the second syntax tree that the symbol index builds for a file that is already open; allocator retention after indexing (evidence for ADR 0064 E-05, which needs separate approval); the resident size of the program file; the same split on physical machines with a GPU, and on Windows and macOS.

## Amendment 2026-12-24: Stage C regressions as workloads (owner)

Source: ledger extension-management-validation.md#em-016-owner. Carry the EM-016 regressions as explicit workloads against the same pair of revisions (EM-006 `1f90c9d` and `ef92b1c`), with the same release settings, alternating runs on one machine and the recorded commands: first interface and first frame, session open, workspace switching, first version control action, idle and 900 KB file memory. Attribute the speed regressions before optimising them.

Priorities across Phase 4H: reuse of the open document's syntax tree by the indexer (P4H-009); duplicate parsing and temporary allocations (P4H-009); indexing worker lifetime (P4H-009); allocators, reclamation and contention (P4H-006); native rendering and presentation memory (P4H-016); resident code footprint (P4H-012); start-up (P4H-004), workspace switching and first version control action (here).

Measure throughput, concurrency, input latency, peak memory and retained memory. Keep functionality, semantic correctness and responsiveness: no blanket cache reductions and no feature removal to improve a figure.

## Amendment 2026-12-25: baseline detail

Retain EM-015 mapping series (135.4 to 165.9 MiB idle app PSS; end of Phase 3 b2cf944 at 158.9 MiB), EM-016 core series (47.7–49.1 to 64.3–65.6 MiB), 900 KB file and repeated-session/decorations workloads. Record first interface/frame (67/96 to 92/123 ms), corpus open (3.2–3.3 to 4.6–6.4 ms), workspace switching and first VCS (1.5–1.6 to 2.2–2.5 ms). Preserve raw samples where available; distinguish environment mismatch and series, live heap, allocator retention, resident code, renderer/driver mappings, peaks, threads and external processes. Rebuild matched revisions and Phase 4 acceptance revision, compare interleaved runs using existing repeat policy. Report platform-specific metrics and variation; attribute before optimisation. P4H-017 records each disposition.

## Amendment 2026-12-25: agent, skill and capability management

Include P4-035A metadata-only discovery/preview and selection workloads, startup unopened AI on/off, small and large multi-root catalogue, malformed inputs at bounds, hidden/closed/disabled idle and repeated lifecycle. Compare process-tree memory, CPU, owner/UI latency, context bytes and retained memory with matched build/config; no numerical gates or assumed gain.

## Amendment 2026-12-27: open parts of Phase 4

From /docs/docs/roadmap/phase-4-validation.md#p4-043-assigned.

- The workloads of the Phase 4 acceptance (#p4-043-measurements, builds `b2cf944c` and `0b3d883a`) are kept as regression workloads.
- The owner's priorities: /docs/docs/roadmap/phase-4-validation.md#p4-043-priorities. Find the change behind the cost of terminal output and of typing first.
