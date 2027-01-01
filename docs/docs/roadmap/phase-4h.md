---
title: Phase 4H — Performance and hardening
---

# Sorite — Phase 4H: performance, resource efficiency and distribution hardening

:::info[Standing owner decisions (2026-12-17)]

Recorded in [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md).

**Verification policy.** No intermediate phase is gated on owner-run, manual hardware or physical-machine verification. Those checks (hardware performance, manual accessibility and screen readers, input methods, GPU, scaling, HiDPI and multi-monitor, physical install and launch, manual OS integration, the owner-run kit) are deferred, not waived, to the final Phase 5 production qualification checkpoint (FINAL-000). Automated correctness, security, integration and applicable CI verification stay mandatory and are not weakened.

**Frontend roles.** The native frontend is the default desktop IDE. The WebView frontend is the foundation for the future browser and cloud IDE (its desktop host is not assumed cloud-ready). Both stay maintained, buildable and tested on the same shared core and contracts. No public release is authorised.

:::

Status: **accepted by the owner on 2027-01-01** with its open findings ([decisions](./phase-4h-validation.md#p4h-017-decided)). This is not an approval of a production release. Started on 2026-12-27. Requested on 2026-12-09. The work queue is `/next-impl/phase-4h/`. What was done and measured is in the [ledger](./phase-4h-validation.md).

## Objective

Measure Sorite with its full feature set on representative workloads, remove the bottlenecks the measurements show, settle the open proposals from [Phase 2.5H](./phase-2-5h.md), and close outstanding security and reliability limitations. All functionality, security guarantees and architectural boundaries are preserved.

## Rules

- Profile before optimising. A change is adopted only with a measured improvement larger than run-to-run noise, documented trade-offs and correctness regression tests.
- Unsuccessful experiments and rejected alternatives are recorded.
- Numbers always carry their environment. Results from a software-rendered virtual machine are never presented as hardware results.
- Timing is never a CI gate. Deterministic resource-safety checks may gate.
- Experiments are not decisions: binary IPC, the allocator, view caching and WebView settings are adopted only on evidence.
- No rendering-framework migration. P4H-016 is an assessment for the owner.

## Requirements and where they are planned

| Spec section | Requirement area | Packages |
|---|---|---|
| 1 | Binary IPC for large documents (approved; superseded on 2026-12-28) | P4H-005 |
| 2 | Native WebView idle overhead (low priority) | P4H-008 |
| 3 | Memory allocator evaluation (approved experiment) | P4H-006 |
| 4 | Adaptive editor view lifecycle (approved) | P4H-007 |
| 5 | Binary size (approved) | P4H-012 ([done](./phase-4h-validation.md#p4h-012)) |
| 6 | Production installers, signing, distribution (deferred; design only) | P4H-015 ([done](./phase-4h-validation.md#p4h-015)) |
| 7 | Rendering architecture reassessment (conditional; assessment only) | P4H-016 ([done](./phase-4h-validation.md#p4h-016)) |
| 8 | Full IDE performance assessment | P4H-001, P4H-017 |
| 9 | Native hardware benchmarking | P4H-003 |
| 10 | Performance regression infrastructure | P4H-002 |
| Owner brief, section 7 | Startup and readiness; background work; process-tree governance; caches; security and reliability limitations | P4H-004, P4H-009 to P4H-011, P4H-013, P4H-014 |

## Packages

| Package | Title | Priority | Outcome |
|---|---|---|---|
| P4H-001 ([done](./phase-4h-validation.md#p4h-001)) | Benchmark methodology, workloads and post-Phase 4 baseline | P0 | Fix the method, workloads and environment records for all Phase 4H measurements, and capture the baseline of the post-Phase 4 build before anything is optimised. |
| P4H-002 ([done](./phase-4h-validation.md#p4h-002)) | Performance regression infrastructure | P0 | Keep performance visible over time with stored raw results, workload budgets and leak detection, without timing gates on shared runners. |
| P4H-003 ([done](./phase-4h-validation.md#p4h-003)) | Native hardware benchmarking | P0 | Obtain or prepare reproducible physical-hardware results on Windows x64, macOS Apple Silicon, macOS Intel where available and Linux x64. |
| P4H-004 ([done](./phase-4h-validation.md#p4h-004)) | Startup, time to usable editor and semantic readiness | P1 | Find and remove avoidable startup cost with the full Phase 4 feature set present, measuring first frame, usable editor and semantic readiness separately. |
| P4H-005 ([superseded](./phase-4h-validation.md#p4h-005), not implemented) | Binary transport for large documents | P1 | Move large document contents between the core and the frontend without JSON escaping and extra copies, keeping revision and synchronisation guarantees. |
| P4H-006 ([done](./phase-4h-validation.md#p4h-006)) | Memory allocator evaluation | P1 | Run a controlled comparison of the platform allocators with mimalloc and any other justified candidate, and adopt a replacement only on measured benefit. Measured on the native workbench; `mallopt`/`malloc_trim` (unsafe register entry E-05) only last and only with [ADR 0064](../adr/0064-unsafe-rust-exception-policy.md) section 8 evidence. |
| P4H-007 ([done](./phase-4h-validation.md#p4h-007)) | Adaptive editor view lifecycle | P1 | Drop what can be made again of files nobody works in, within a stated limit, and keep choosing a tab fast with up to 1,000 of them. Done for the native workbench; the WebView's cache of four views is frozen with it. |
| P4H-008 ([done](./phase-4h-validation.md#p4h-008)) | Native WebView idle and rendering overhead **(checkpoint)** | P2 | Investigate engine-level idle cost on WebKitGTK, WKWebView and WebView2 and act only where the measured gain justifies it. |
| P4H-009 ([done](./phase-4h-validation.md#p4h-009)) | Background work, indexing and search at scale, watcher efficiency | P1 | Verify and tune scheduling, cancellation, indexing, search and file watching on large repositories and long sessions. |
| P4H-010 ([done](./phase-4h-validation.md#p4h-010)) | Language-service, debugger and process-tree resource governance | P1 | Account for and govern the whole process tree: language servers, hosts, debug adapters, terminals and WebView processes, in multi-root and polyglot workspaces. |
| P4H-011 ([done](./phase-4h-validation.md#p4h-011)) | Cache sizing and eviction audit | P1 | Inventory every cache and queue, confirm its bound and eviction policy, and size defaults from measurements. |
| P4H-012 ([done](./phase-4h-validation.md#p4h-012)) | Binary and archive size | P2 | Reduce executable, archive and distribution size on all platforms without harming runtime performance or the ability to symbolicate crashes. |
| P4H-013 ([done](./phase-4h-validation.md#p4h-013)) | Security hardening of outstanding limitations | P0 | Close or explicitly accept the outstanding security limitations in version control, trust, process isolation and credential handling. |
| P4H-014 ([done](./phase-4h-validation.md#p4h-014)) | Reliability and data integrity under stress **(checkpoint)** | P0 | Prove recovery and data integrity under long sessions and faults with the optimised build. |
| P4H-015 ([done](./phase-4h-validation.md#p4h-015)) | Distribution architecture assessment | P2 (design only) | Document a production distribution strategy for the owner's decision, without acquiring credentials or publishing anything. |
| P4H-016 ([done](./phase-4h-validation.md#p4h-016)) | Evidence-based rendering architecture reassessment | P2 (assessment only) | Reassess the rendering architecture from Phase 4H evidence and give a recommendation, without starting any migration. |
| P4H-019 ([done](./phase-4h-validation.md#p4h-019)) | Reliability follow-ups ([from the acceptance of P4H-014](./phase-4h-validation.md#p4h-014-required)) | P1 | Explain the rise of memory on Windows, run the long window sessions on all systems, and keep them as regression tests. |
| P4H-017 ([accepted](./phase-4h-validation.md#p4h-017-decided)) | Full performance assessment and Phase 4H acceptance **(checkpoint)** | P0 | Produce the comprehensive performance assessment and stop for owner review. |

## Completion

Phase 4H ends with the performance assessment and acceptance (P4H-017), including [phase-end product documentation](../development/product-documentation.md) for any user-facing change, then stops for owner review. Production distribution, signing, major architectural change and any rendering replacement need separate explicit approval.

## Amendment 2026-12-23: contextual extension profiles and recommendations

P4H-004/009/010 and P4H-017 include P4-035 [contextual recommendation profiles](../architecture/platform/extension-management.md#amendment-2026-12-23-contextual-extension-profiles-and-recommendations): startup/first edit versus recommendation readiness, large/polyglot dependency churn, cache and queue bounds, cancellation, idle CPU, process-tree memory, activation/reclamation, and workspace switches. Record comparable advisory measurements; no numerical CI gate. Phase 4E repeats the workload with its expanded catalogue.

## Amendment 2026-12-23: adaptive hybrid intelligence

[Adaptive hybrid intelligence](../architecture/adaptive-hybrid-intelligence.md) adds matched baseline and regression instrumentation (001/002), startup and query routing (004/009), Rust-first configuration and retention experiments and existing cache audit (010/011), and independent owner-reviewed adoption decision (017). Performance remains advisory; no semantic degradation or unapproved default change.

## Amendment 2026-12-23: verified hybrid intelligence

Apply [verified hybrid intelligence](../architecture/adaptive-hybrid-intelligence.md#verified-hybrid-intelligence-differential-verification-and-capability-promotion) to existing matched benchmarks and resource policy. P4H-009 owns operation-specific LSP deadlines and duplicate-work prevention; 010 owns lifecycle/cost comparisons; 017 reviews scope-specific native promotion and policy/default changes against independent correctness and matched measurements. No extra permanent runtime or numeric CI gate.

## Amendment 2026-12-23: analyser feature ownership and selectable runtimes

P4H-009/010 measure per-feature native substitution and actual external analyser computation suppression, separately from presentation/query hiding; review supported controls, dependencies, user overrides, fallback and matched correctness/resource results at P4H-017. See [shared specification](../architecture/adaptive-hybrid-intelligence.md#analyser-feature-ownership-and-selectable-runtimes). Existing defaults retained until evidence and approval.

## Amendment 2026-12-23: optional tooling and launched application monitor

P4H-010/011 measure P4-037/037A's optional tool lifecycle, application-monitor sampler/history overhead, multiple-view subscriptions, collector overhead and reclamation, managed store/download cache usage and lease-safe cleanup. P4H-015 assesses minimal default distribution and optional verified offline language-tool packs (design only). Preserve installed offline functionality, version pins and approval gates. See [toolchains](../architecture/toolchains.md#amendment-2026-12-23-discovery-first-optional-tools-and-language-version-fallback) and [resource monitor](../architecture/resource-monitor.md#amendment-2026-12-23-launched-application-monitoring-and-profiler-integration).

## Amendment 2026-12-24: agent effectiveness benchmark

Requested by the owner when P4-034A was accepted. P4H-018 ([prepared](./phase-4h-validation.md#p4h-018); no model run yet) adds the [Sorite Agent Effectiveness Benchmark](./agent-effectiveness-benchmark.md). It compares the same AI agent on identical engineering tasks with and without Sorite access, with pinned models, revisions and toolchains, independent sessions, repeated trials and randomised order. The baseline is not artificially restricted. Deterministic tool effectiveness is kept apart from model-driven development effectiveness. It reuses the dogfooding corpus, perf harness, agent audit records and shared capabilities, and runs outside the normal IDE runtime. Measurement infrastructure is prepared now. Model-driven comparisons wait for consent, authentication and cost decisions. No productivity claim is made without comparative evidence.

## Amendment 2026-12-25: EM-016 follow-up

Carry the matched EM-015/016 regressions to Phase 4H as named workloads, not accepted permanent outcomes: see [memory attribution](./extension-management-validation.md#em-015-memory) and [matched measurements](./extension-management-validation.md#em-016-measurements). P4H-001 preserves comparable revisions and raw evidence; 004 addresses startup; 009 prioritises revision-safe reuse of existing syntax trees/derived facts, duplicate parsing and worker lifetime, workspace switch and VCS latency; 006 compares allocator choices under existing unsafe approval rules; 012 measures resident program pages separately from binary size; 016 profiles native rendering without reopening frontend selection; 017 records each disposition. Preserve useful functionality, correctness, responsiveness and advisory-only performance assessment. Linux software-rendered findings do not establish hardware or cross-platform outcomes. P4H-018 must address the shared-trial-workspace and evaluator limitations before authorised model comparisons ([benchmark specification](./agent-effectiveness-benchmark.md)).

## Amendment 2026-12-25: agentic workbench measurements

[AW-013](./agentic-workbench-validation.md#aw-013) leaves these to Phase 4H. P4H-001: keep the `conversations` and `ai` workloads and `sorite-perf --conversations` in the baseline, on hardware with a slow disk too. P4H-011: the memory a conversation store keeps after 10,000 messages were added (about 13 MiB of process memory for bounded caches, not returned when AI is turned off) and the transcript text of open tabs. P4H-009: activation with 2,000 conversations reads every record (9 ms). P4H-014: a full or failing disk under a long run.
