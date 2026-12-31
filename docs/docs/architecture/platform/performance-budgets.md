---
title: Platform performance requirements (proposed)
sidebar_label: Performance budgets
---

# Platform performance requirements

:::info[Status]

Accepted with ADRs 0050 to 0058. Budgets are advisory engineering objectives: per [AGENTS.md](https://github.com/rowan-smith/Sorite/blob/main/AGENTS.md), no numeric threshold may gate CI, a merge or a release. Structural invariants are correctness properties and are tested. The baseline is PF-001 and the comparison after Phase 3A is in the [PF-016 checkpoint](../../roadmap/phase-3a-validation.md#pf-016-phase-3a-checkpoint), both from one virtual machine with software rendering; physical hardware is pending verification.

:::

The platform foundations must cost nothing when unused and must never sit between a keystroke and the screen. This page separates what is enforced by tests (invariants) from what is measured and reviewed (budgets).

## Invariants (tested, required)

These are properties of the design, checked by functional tests. They are not benchmark thresholds.

| Id | Invariant | How it is tested |
|---|---|---|
| I-1 | No extension, agent or endpoint handler is called synchronously from `Ide::edit`, the replica update path, or any paint or layout path | A counting fake handler registered for every contribution point; typing and rendering workloads assert zero calls during the edit and paint calls |
| I-2 | No registry lookup, access check or event dispatch on the edit path beyond marking an invalidation | Code structure plus the same test: marking is a set insertion |
| I-3 | With no extension active and no AI run, the foundations add no thread and no process | Thread and process-tree count before and after session start |
| I-4 | An installed, inactive extension runs no code and holds no instance or process | Activation counters stay at zero until a declared event |
| I-5 | Every contract call has a deadline and can be cancelled; a hung handler does not block the owner thread | Hostile handlers: hang, slow, flood |
| I-6 | Every queue, buffer, feed and cache introduced has a stated bound and overload behaviour | Bound tests, as for the existing queues |
| I-7 | Deactivation, disabling, trust revocation and shutdown release what activation acquired: threads, processes, registry entries, subscriptions | Leak tests over repeated enable and disable cycles |
| I-8 | Invalidations carry no content and are coalesced and capped per turn | Type-level (the enum) plus a storm test |
| I-9 | A late result for an older revision, epoch or generation is dropped | Existing ticket tests extended to registry calls |
| I-10 | Background callers cannot starve user input on the owner thread | Flood test with per-caller limits: user jobs are served first |

## Budgets (measured, advisory)

Existing objectives stay as they are. Phase 3A adds budgets for its own overhead, expressed **relative to a baseline measured in package PF-001** at the commit Phase 3A starts from, on the same machine, with the existing drivers (`tools/perf`, the WebView workloads).

### Existing objectives (unchanged)

| Objective | Target | Last recorded |
|---|---|---|
| Idle memory, whole process tree | Under 150 MiB (about 200 MiB at first) | Native: 140 MiB with one file, 147 with a folder, 178 with 50 files (2026-12-31). Frozen WebView about 249 MiB |
| Warm start to usable window | Under 300 ms | Native: 108 ms (2026-12-31). Frozen WebView about three times that |
| Typing to frame, p95 | Under 25 ms, preferably 16.7 ms | Native: a picture for a key in a 100 KB file takes 2.8 ms of processor time (2026-12-31). Core: 0.05 ms at 100 KB, 0.08 ms at 900 KB. The time until it is on a screen was not measured |
| Idle CPU | Near zero | 1.7 % of a processor with a folder open, most of it the software drawing of the VM (2026-12-31) |

### Platform overhead budgets (new)

| Id | Budget | Measured by | Why this size |
|---|---|---|---|
| B-1 | Core keystroke time at 100 KB and 900 KB within run-to-run noise of the baseline | `tools/perf` keystroke workloads | Nothing was added to the path (I-1, I-2) |
| B-2 | Session creation plus opening the 500-file sample: no more than 10% over the baseline, and no more than 1 ms absolute increase | `tools/perf` session workload | Registration is table inserts from static data |
| B-3 | Whole-tree idle memory with only built-in contributions: no more than 2 MiB over the baseline | Idle memory driver | Registries hold descriptors, not state |
| B-4 | Each installed, inactive declarative (Tier 0) extension: no more than 64 KiB retained (reduced from 256 KiB at PF-016) | Idle memory with 0, 10 and 100 synthetic extensions | The manifest limit is 256 KiB (Existing) |
| B-5 | Owner-thread work per job after core invalidations replace fingerprinting: lower than the baseline for the bridge workloads, and independent of the number of open documents | WebView bridge workloads; a workload with 100 open documents with diagnostics | This is the one change expected to reduce work |
| B-6 | Dispatch of a native command or capability: within noise of a direct method call for the same operation | Micro-benchmark, reported with variance | One indirect call plus an access check |
| B-7 | Access check: constant time in the number of registered items and extensions | Micro-benchmark at 10, 1,000 and 10,000 entries | Lookup by id |
| B-8 | Events delivered per owner turn stay within the existing cap of 64 | Storm workload | Existing bound |
| B-9 | Clean and incremental build times for both workspaces recorded before and after `ide-contracts` and the ADR 0042 extraction | `cargo build --timings` in PF-001, 013D, 013E | No target: the numbers inform later decisions |

The owner set B-2 to B-4 at the PF-016 checkpoint (2026-12-11): B-2 and B-3 confirmed, B-4 reduced to 64 KiB, B-5 kept with the remaining document-count-dependent work in P4-040. Budgets are not relaxed to accommodate measured regressions.

### Budgets by layer

The owner asked (amendments to ADR 0044) that budgets be stated per layer, so that a regression is attributed to the layer that caused it and a frontend change is not blamed for a language server. Every measurement names its layer.

| Layer | What is counted | Owner of the budget | Budgets that apply |
|---|---|---|---|
| **Frontend overhead** | The frontend process with an empty workspace and no document: window, renderer, fonts, accessibility tree, input | Native frontend queue (NF-009 harness; targets in ADR 0044) and the WebView workloads while that frontend ships | Start to usable window, idle memory of the frontend alone, frame time, input latency from event to presented frame |
| **Core document costs** | `ide-text` and the core for open documents: buffer, undo history, syntax trees, edit application | Phase 3 and this plan | B-1 (keystroke), memory per open document by size, edit and undo time |
| **Platform overhead** | Registries, access checks, invalidations, proposals, installed inactive extensions | This plan | B-2 to B-8 |
| **Language services** | Language servers, debug adapters, toolchain discovery and their child processes | Language and toolchain packages | Per-service memory and start time, reported per process and never folded into the frontend or core figure |
| **Complete workspace** | The whole process tree for a named scenario (the 500-file sample with one language server; a large repository) | Checkpoints | The existing whole-tree objectives above |

The native frontend specification uses four scopes with the same names: frontend overhead, core document cost, language services and complete workspace. This page adds one, **platform overhead**, for the cost of the registries and checks introduced here. In a four-scope report it is counted inside core document cost and reported as its own line.

**Recording conditions.** Every frame-time, latency or memory result records the display resolution, the scale factor and the refresh rate of the display it was taken on, the renderer in use, and whether the session was headless or virtual. Results taken under a virtual display are labelled as such and are not compared with physical-hardware results. The ledger entry format in PF-001 has fields for these.

**Attribution rule.** A change fails its budget only in the layer it touches. If a whole-workspace figure moves and no layer figure explains it, the investigation is recorded before the change is accepted.

### Budgets for later tiers (set by their packages)

| Area | Budget is set by | Constraint from this specification |
|---|---|---|
| Declared adapters (Tier 1) | PF-014 | Same accounting as language servers: on demand, idle shutdown, counted in the process-tree total |
| Executable runtime (Tier 2) | P4-036, using the measurement plan in the [extension platform](./extension-platform.md#what-the-evaluation-must-measure) | Zero idle cost when inactive; activation and round-trip figures reported, not assumed |
| Isolated views (Tier 3) | Their package | Exist only while visible; memory returned when closed (the frontend investigation found this requires a separate process) |
| AI agents | Phase 3 036, P4-033 | Existing limits (iterations, tokens, wall time, files, cost) plus per-caller owner-thread limits |
| Remote | P4-039 | Coarse contracts and invalidations; no chatty per-line calls |

## How the architecture preserves each requirement

| Requirement | Mechanism |
|---|---|
| Lazy activation | Activation events; registration is data only; supervised services start on first use; subsystem workers start on first use |
| Bounded memory | Budgets on every entry and caller; caps on active hosts and services; the bounded change feed is shared, not duplicated |
| Minimal start-up overhead | Static registration tables; no extension code; `PATH` and tool lookups deferred to first use |
| Near-zero overhead for unused capabilities | I-3, I-4; one Cargo feature per ecosystem for builds that omit it |
| Responsive editing | I-1, I-2; contributions observe revisions after the fact and answer for visible ranges asynchronously |
| Cancellable background work | One cancellation token and deadline on every call; pools instead of one-shot threads |
| Efficient incremental computation | Invalidations name what changed, so consumers refetch only that; results are tied to revisions |
| Predictable cleanup | The subsystem lifecycle (`shutdown`, `permission_changed`, `roots_changed`); the supervised-service policy; I-7 |

## Measuring

- Memory is always the **whole process tree**: the host, web processes, language servers, adapters, extension hosts and any helper. Proportional set size is used on Linux to avoid double counting shared pages (Existing practice).
- Every report states hardware, operating system, renderer, versions, workload, sample count and variability, and whether the machine was a CI runner, a virtual machine or physical hardware.
- Tail latency (p95, and p99 where there are at least 100 samples) is reported for interactive paths.
- A regression is judged against the baseline from the same machine and session.

## Regression acceptance

A Phase 3A package is acceptable on performance when:

1. Every invariant test it touches passes (required; these are functional tests).
2. Its ledger entry reports the budgets it could affect, with before and after figures from the same environment, or states that it changed no measured path and why.
3. Any figure outside its budget is explained, with the trade-off and a follow-up, for the owner's decision at the checkpoint. It does not fail CI.
4. No figure is estimated, extrapolated or copied from another environment.

## Hardware and the separate efficiency investigation

- Physical hardware being unavailable does not block implementation (owner decision). A measurement that needs it is recorded as **pending verification** with what was measured instead and on what; it is never reported as taken.
- B-2 to B-4 were confirmed or set at the PF-016 checkpoint. Figures from a virtual machine are never presented as definitive production performance.
- These budgets cover the overhead of the platform foundations only. Language-service memory, persistent semantic intelligence, indexing, background resource coordination and allocation efficiency belong to a separate investigation that this plan does not supersede. That investigation also owns the extra core memory found at PF-016 (F-4): attribution of executable mappings, read-only data, allocator overhead and retained heap.

## What was not measured

- Any cost of the proposed registries, events or access checks: they do not exist yet.
- Build times.
- Any extension runtime.
- Anything on physical hardware. The roadmap lists hardware access as an open owner decision.
