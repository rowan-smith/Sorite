# P4H-010 — Language-service, debugger and process-tree resource governance

**Task identifier:** P4H-010. **Phase:** Phase 4H — Performance, reliability and hardening. **Priority:** P1.

## Objective

Account for and govern the whole process tree: language servers, hosts, debug adapters, terminals and WebView processes, in multi-root and polyglot workspaces.

## Relevant architectural context

Owner brief section 7. rust-analyzer alone adds hundreds of MiB; several services multiply it. The resource monitor (Phase 3 030) and unloading policy (P4-010) exist.

## Dependencies and prerequisites

P4H-001.

## Existing implementation to inspect or reuse

Resource monitor; lifecycle owners; ide-process session trees.

## Functional requirements

- Process-tree measurements per workload separating IDE and toolchain cost.
- Review of idle-unload defaults, per-service memory budgets with user-visible warnings, and restart limits.
- Multi-root and polyglot overhead: shared versus duplicated service instances.
- Process lifecycle audit: no orphaned processes after close, crash or trust revocation on each OS.

## Architectural and integration requirements

- Budgets are advisory to the user and enforced only through lifecycle owners, never by killing arbitrary processes.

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

- No modification of third-party servers.

## Required automated and manual tests

- Orphan checks on all OSes.
- Unload and restart under load.

## Measurable acceptance criteria

- After closing each workload, no owned process remains and memory returns to the idle baseline within the recorded bound.

## Required documentation and ADR updates

- performance.md.
- architecture/process-supervision.md.

## Known risks and limitations

- Server memory is largely outside Sorite's control; transparency is the deliverable.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4h.md. Load only the skills named here: performance, cross-platform-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4H-010 to the ledger /docs/docs/roadmap/phase-4h-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4h(010): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Uses the supervised-service policy (PF-011) and the per-origin accounting of the registries. Language-service memory and background resource coordination are investigated here and in the neighbouring packages on their own evidence; Phase 3A set no targets for them.

## Amendment 2026-12-11: task limit (ADR 0063, amendment 5)

Approved by the owner with ADR 0063. Phase 3 018 raised the number of tasks that run at once from 2 to 4 so a compound backend and frontend can run beside a build. The owner keeps 4 provisionally: review it here with the process-tree accounting, as a governed budget rather than a permanent architectural constant.

## Amendment 2026-12-11: debug sessions (ADR 0066)

Approved by the owner at the Phase 3 019 checkpoint. Four live debug sessions at once (`MAX_LIVE_SESSIONS`, child sessions included) is provisional. Review it together with task concurrency (the four-task limit above), language-service resource use and the shared resource governance of this package, as a governed budget rather than a constant.

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12, queue /next-impl/agentic-workbench/). Agent-owned process trees, the conversation store and the AI run set are governed resources with stated bounds; Sorite AI disabled must leave no AI thread, timer, cache or process.

## Amendment (2026-12-16): embedded regions (ADR 0096)

Include embedded regions in the aggregate workspace resource and lifecycle verification:
- the region sets the syntax worker keeps (about 234 KB for 512 regions in the advisory baseline);
- region analysis results (64 per document, 256 in total);
- region jobs on analyser workers;
- clean-up when documents close or extensions are disabled.

The ledger's region-discovery figures are the advisory baseline.

## Amendment 2026-12-17: Phase 3 advisory measurements not yet taken (owner decision, review MV-7)

The owner deferred the outstanding advisory measurements of Phase 3 039 to the Phase 4H packages. This package measures: profiler and resource-monitor overhead beyond the Phase 3 030 measurements. Advisory only, no numerical gate; VM and CI figures are labelled as such. This does not waive the physical-hardware verification, which is deferred to the end of Phase 5 (FINAL-000).

## Amendment 2026-12-17: language-server start under contention (owner decision, MV-3)

On a Windows x64 CI runner, csharp-ls missed Sorite's 60 s initialisation limit in 4 of 7 runs while other .NET builds ran beside it. Run alone, it started and the test passed in about 13 s. The owner approved running that test on its own for MV-3. The 60 s limit is unchanged, and the result under contention is recorded as a known limitation, not as verification ([MV-3](../../docs/docs/roadmap/phase-3-acceptance.md#mv-3-limits)). Production behaviour is not changed just to fit CI resource contention. Running the test on its own is not the permanent fix.

This package must:

- **Startup priority.** Prioritise language-server start-up, so the servers for open and visible documents start before background work.
- **Bounded background concurrency.** Bound background builds, indexing and restores so they cannot starve a starting server. Coordinate with P4H-009.
- **Adaptive initialisation.** Replace the fixed initialisation limit with a policy that tells a slow start under load from a hung server. For example: progress-aware deadlines, a load-scaled grace period, and a visible "still starting" state with retry. Every limit stays bounded.
- **Never block editing.** Language-server initialisation must never block the workbench. Editing stays available, and semantic features appear progressively as servers become ready. Add tests for this.
- **Contention benchmark.** Add a separate resource-contention benchmark: language-server start, first diagnostics and first completion while concurrent builds, indexing and other workloads run, on each OS. Like other benchmarks it is advisory (ADR 0098), and its conditions are recorded.

## Amendment 2026-12-20: memory-pressure unloading (owner decision at the P4-010 checkpoint)

P4-010 unloads language services only after the idle grace, and through the resource monitor's manual Unload and Restart. Add memory-pressure unloading and reclamation of service and evaluation resources here. Requests made while a service restarts are already held and answered (P4-010).

## Amendment 2026-12-23: contextual extension profiles and recommendations

Measure profile catalogue overhead, activation on actual demand, workspace switches and reclamation. Detection alone must not start language servers or extension processes. Preserve shared owners, explicit grants and disable-is-dead; report actual process-tree memory/CPU and reclamation.

## Amendment 2026-12-23: adaptive hybrid intelligence

Implement Rust-first reversible experiments per /docs/docs/architecture/adaptive-hybrid-intelligence.md. Attribute whole-tree memory, test version-supported priming/concurrency/LRU/check scheduling; preserve semantic scope, explicit full checks, build context, trust and correctness. Evaluate sharing, hysteresis, leases, restart cost and Economy/Adaptive/Full modes; no arbitrary kills, workspace splitting or upstream fork. Baseline default pending owner review.

## Amendment 2026-12-23: verified hybrid intelligence

Measure native, csharp-ls, stock Roslyn and extended Roslyn (when authorised) sequentially on equivalent workloads, other providers incrementally: whole-tree PSS/RSS as available, incremental native overhead, peak/retained/reclaimed memory, CPU, first useful/authoritative result, warm/edit latency and avoided activation. Pair with differential correctness coverage and independent oracles. Evaluate scope-specific native promotion and validated policy modes through existing owner checkpoint. No default change or multiple resident C# servers without separate approval.

## Amendment 2026-12-23: analyser feature ownership and selectable runtimes

Build the per-provider feature optimisation matrix and measure one control at a time: client request suppression versus actual server feature disable versus shared cache/workload tuning. Verify version/platform support and effective state; native substitution only after capability/context correctness and measured benefit, near parity explicit opt-in. Keep dependencies and full explicit semantic operations, compatible shared-provider requirements, reversible restore/fallback, coalesced restart and generation protection. Measure matched whole-tree memory/CPU/latency and correctness/coverage; record unsupported controls and no-benefit switches. P4H-017 reviews defaults/promotions. No silent scope narrowing or duplicate server. See /docs/docs/architecture/adaptive-hybrid-intelligence.md.

## Amendment 2026-12-23: optional tooling and launched application monitor

Measure launched application monitor and optional collector overhead alongside IDE resource governance: same workload with sampler hidden/shown, multiple visible consumers, compound runs, attached profiling/counters and target exit. Separate app and profiler/adapter overhead, use correct OS metrics and observed peaks, verify no hidden sampling unless explicitly enabled, no unrequested tool install/activation, no collector leak. Tune only existing sampler/owner leases and bounded history; no extra polling subsystem. Compare startup/discovery costs with external/managed/offline/missing tools and language-version fallback. Advisory measurements, required deterministic correctness/cleanup.

## Amendment 2026-12-26: carried from AG-019 and AW-014 (owner)

Source: /docs/docs/roadmap/agentic-operation-validation.md#ag-019-owner, /docs/docs/roadmap/agentic-workbench-validation.md#aw-014-owner.

- Processor time and memory for each agent, over the whole process tree. Today the Agents window says "unavailable".

## Amendment 2026-12-27: open parts of Phase 4

From /docs/docs/roadmap/phase-4-validation.md#p4-043-assigned.

- Unload language services when memory is short, not only when idle (P4-010).
- csharp-ls misses references of other target frameworks on Windows; compare a second server for more languages than C# (P4-042).
- Memory of language servers and the time until they answer after a cold start are a priority of the owner.

## From P4H-007 and P4H-008

- Language servers keep every open file in their own memory, also with hundreds of tabs.
- rust-analyzer needs more than 45 s on this repository until it answers. Two sessions through the CLI in a row waited in vain.
- Opening a preview in the window takes about 0.5 s more than the preview host needs alone on the CI machines for Windows and macOS (0.03 s on Linux): /docs/docs/roadmap/phase-4h-validation.md#p4h-008-other.

## From P4H-009 (2026-12-28)

- Two agent runs with their own test runs at once, over the whole process tree (amendment of 2026-12-12 to P4H-009).
- The comparison of native and provider answers on matched questions (amendment of 2026-12-23 to P4H-009, verified hybrid intelligence).
- An index with one worker while a server loads did not help rust-analyzer on four processors (/docs/docs/roadmap/phase-4h-validation.md#p4h-009-server-start). Fewer processors and other servers were not tried.
