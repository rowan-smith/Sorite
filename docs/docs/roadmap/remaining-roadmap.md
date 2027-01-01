---
title: Remaining roadmap (Phases 3 to 5)
---

# Remaining roadmap: Phases 3 to 5

:::info[Standing owner decisions (2026-12-17)]

Recorded in [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md).

**Verification policy.** No intermediate phase is gated on owner-run, manual hardware or physical-machine verification. Those checks (hardware performance, manual accessibility and screen readers, input methods, GPU, scaling, HiDPI and multi-monitor, physical install and launch, manual OS integration, the owner-run kit) are deferred, not waived, to the final Phase 5 production qualification checkpoint (FINAL-000). Automated correctness, security, integration and applicable CI verification stay mandatory and are not weakened.

**Frontend roles.** The native frontend is the default desktop IDE. The WebView frontend is the foundation for the future browser and cloud IDE (its desktop host is not assumed cloud-ready). Both stay maintained, buildable and tested on the same shared core and contracts. No public release is authorised.

:::

This page is the plan for all remaining work up to a dependable daily-driver IDE. It was written on 2026-12-09 from the owner's planning brief, the three phase specifications supplied that day and a review of the repository at commit `9d8be54` (Phase 3 package 012 in progress). It is a plan: nothing below is implemented unless a validation ledger says so.

The work queue is `/next-impl/`. Each package there is a self-contained task. Take them in the order below, lowest remaining file first.

## Phase structure

```mermaid
flowchart LR
  P3[Phase 3 remaining<br/>012 to 039 plus 013A to 013E] --> P4[Phase 4<br/>43 packages]
  P4 --> P4H[Phase 4H<br/>19 packages]
  P4H --> P4E[Phase 4E<br/>first-party extensions]
  P4E --> P5[Phase 5 Architect<br/>20 packages]
  P5 --> F[Final acceptance]
```

| Order | Phase | Purpose | Queue | Requirements |
|---|---|---|---|---|
| 1 | Phase 3, remaining | Language expansion, run and debug, artifacts, tests, packages, profiling, desktop maturity, AI, distribution preview; **shared toolchain management inserted first** | `phase-3/` | [Phase 3](./phase-3.md) |
| 1A | Phase 3A, platform foundations (approved 2026-12-10) | Shared contract types, registries used by first-party features, core events, one access model, subsystem ownership, manifest format 4, AI registries and the interoperability seam. No user-facing feature | `platform-foundations/`, interleaved with Phase 3 in three stages | [Phase 3A](./phase-3a.md) |
| 2 | Phase 4 | Indexing, project model, solution-wide navigation and refactoring, inspections, frameworks, differentiation, AI, extensions, reliability | `phase-4/` | [Phase 4](./phase-4.md) |
| 3 | Phase 4H | Measured performance work, security and reliability hardening, distribution and rendering assessments | `phase-4h/` | [Phase 4H](./phase-4h.md) |
| 4 | Phase 4E, first-party extensions (owner request 2026-12-19) | Optional capabilities that Sorite builds and ships itself as bundled extensions on the approved extension platform; packages added as the owner supplies ideas | `phase-4e/` | [Phase 4E](./phase-4e.md) |
| 5 | Phase 5 | Architect design system and UI and UX maturity | `phase-5/` | [Phase 5](./phase-5.md) |
| 6 | Final | Integrated acceptance and daily-driver readiness | `phase-5-final/` | this page |

**Phase 3 (with 3A, the unified UI and the native frontend migration) was accepted by the owner on 2026-12-18** at revision `29b47db9` ([acceptance](./phase-3-acceptance.md#owner-final-acceptance), [Phase 4 handoff](./phase-4-handoff.md)). The owner squash-merged Phase 3 into `main` (`b2cf944c`) and authorised Phase 4 on 2026-12-18; it runs on its own branch ([Phase 4 ledger](./phase-4-validation.md)).

**Phase 4 was accepted by the owner on 2026-12-27** ([report](./phase-4-validation.md#p4-043)). **Phase 4H was accepted on 2027-01-01** ([report](./phase-4h-validation.md#p4h-017), [decisions](./phase-4h-validation.md#p4h-017-decided)), which is not an approval of a production release. [Phase 4E](./phase-4e.md) has started.

Each phase starts only after the owner accepts the one before it: Phase 4E after Phase 4H (P4H-017), Phase 5 after Phase 4E (P4E-900). Phase 3A is the exception: it runs inside Phase 3, executed by the Phase 3 queue owner (Stage A before 013D, Stage B directly after 013E, Stage C before 018).

## State of the repository at planning time

| Area | State | Evidence |
|---|---|---|
| Shared Rust core, WebView workbench, egui fallback | Implemented (since 2026-12-17 the native workbench is the default desktop IDE and the WebView the browser and cloud foundation, [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)) | Phase 2, 2.5 and 2.5H ledgers; ADR 0029 |
| Rust, C# and Python: semantics, tasks, debugging, prediction | Implemented; verified on Linux x86_64, real tools partly on macOS and Windows CI runners | [limitations](./limitations.md) |
| Multi-root, watcher, ignore service, search, local history, file transactions, contracts | Implemented in Phase 3 001 to 005 | [Phase 3 ledger](./phase-3-validation.md) |
| Provider-neutral version control with Git | Implemented in Phase 3 006 to 010, reviewed at the 010 checkpoint | same |
| Docked views, per-workspace layout, tabs | Implemented in Phase 3 011 | same |
| Outline, breadcrumbs, occurrences; rest of semantic features | In progress (012) | same |
| Java, JavaScript and TypeScript, C and C++ | Not started (014 to 016); TypeScript has highlighting only | limitations |
| Toolchain management | Not started. Every provider searches `PATH` itself | code review; see below |
| Run configurations, advanced debugger, artifacts, tests, packages, profiling, HTTP client, welcome, AI expansion, hosted Git, distribution preview | Implemented (018 to 039); Phase 3 accepted 2026-12-18 | [Phase 3 ledger](./phase-3-validation.md) |
| Persistent indexes, logical project model, solution-wide refactoring, framework intelligence, databases, executable extensions | Not started; Phase 4 | none |
| Physical-hardware results on any platform | None | limitations |

### Findings that shaped the plan

- **Tool discovery is duplicated and `PATH`-bound.** `find_on_path` and direct `PATH` reads appear in the Rust, .NET and Python providers, the task runner, the interpreter listing and the Git provider. A desktop launch therefore misses tools that a terminal finds. Three more language slices were about to copy the pattern.
- **Language coverage claims need a record.** Support is described in prose in the limitations page. There was no matrix that separates verified from planned.
- **Semantics are per document and per server.** There is no project graph, no persistent index, and workspace symbols need a running server.
- **Multi-file saves are not atomic,** which matters once refactorings span projects.
- **Security residuals are known and recorded:** external concurrent Git mutation, repository-controlled Git configuration windows, environment-only credentials, trust is not a sandbox.
- **Performance evidence is from one software-rendered VM.** Open proposals from 2.5H (binary transfer, allocator, live-view limit, caret, stripped binaries) are unresolved.
- **Startup grew by about 50 ms** between 2.5H and the 010 checkpoint; noted for Phase 4H.

## Parallel track: frontend feasibility

On 2026-12-09 the owner accepted the [frontend architecture review](./frontend-architecture-review.md) in principle and asked for a bounded [feasibility experiment](./frontend-feasibility.md) on a native workbench and editor with on-demand WebViews. It runs beside Phase 3 on its own branch. The rendering reassessment (P4H-016) is brought forward into that experiment, so the frontend direction is decided before Phase 3 package 035 and before Phase 5. Until then the WebView stays the default and ADR 0029 is unchanged. If a migration is later approved, Phase 5 and the frontend parts of the queues will be re-planned.

On 2026-12-11 the owner supplied a UI specification and prototype and asked for the unified interface to be built as we go, with delivered work brought onto it and a polish pass at the end. The plan is [Unified UI integration](./unified-ui.md): a foundation and retrofit queue `next-impl/unified-ui/` (UI-001 to UI-008) in the native frontend track after NF-012 and before NF-013, an amendment on every remaining package that has a view, and Phase 5 re-scoped as the polish phase with the new reference in place of the Architect values.

On 2026-12-10 the owner approved, with amendments, [ADR 0044](../adr/0044-native-workbench-and-editor.md) and the [native frontend migration specification](./native-frontend-migration.md): a native workbench (egui first) and host-independent editor with WebViews on demand. The implementation queue is `next-impl/native-frontend/` (NF-001 to NF-029). The foundation (NF-001 to NF-010) is done, and the owner approved checkpoint A on 2026-12-11. That approval accepted [ADR 0045](../adr/0045-initial-renderer-and-caret.md) provisionally and deferred NF-002's wrapping defect to before NF-026 ([decisions](./native-frontend-validation.md#owner-decision-2026-12-11)). NF-011 to NF-025 are done (checkpoint B approved on 2026-12-11), and checkpoint C (NF-026, parity) was presented on 2026-12-15 ([checkpoint C](./native-frontend-validation.md#nf-026-checkpoint-c)); NF-027 waits for the owner. Effects on this roadmap, all detailed in the specification's reconciliation table: the WebView feature set freezes for parity at Phase 3 013E; Phase 3 packages from 018 on build their views natively after NF-018; Phase 2.5 package 014 is closed as superseded; Phase 4H's WebView-specific packages are re-scoped at its start and P4H-016 becomes a confirmation; Phase 5 targets the native frontend after parity (NF-026). The WebView workbench stayed the production default until 2026-12-17, when the owner made the native workbench the default desktop IDE and deferred the physical-hardware, screen-reader and input-method checks to the end of Phase 5 ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)).

## Major changes to the earlier roadmap

1. **Toolchain management moves forward into Phase 3** as packages 013A to 013E, before Java, JavaScript and TypeScript, and C and C++ (014 to 016), so those consume one service. The Phase 4 specification placed it late (workstream 4.13); Phase 4 keeps only the maturity work (P4-037). Design: [toolchain management](../architecture/toolchains.md).
2. **Language implementations move into ecosystem crates** (owner direction 2026-12-09): 013D extracts the provider contract into `ide-language-api` and moves Rust, .NET and Python into `ide-lang-*` crates while it migrates their discovery; 014 to 016 start in their own crates. An extraction, not a rewrite, with no dynamic loading. See [ADR 0042](../adr/0042-ecosystem-language-crates.md).
3. **Language compatibility matrices** become a maintained, evidence-linked record from 013E onward: [language compatibility](./language-compatibility.md).
4. **A dogfooding corpus** of pinned real repositories is set up at the start of Phase 4 (P4-001) and used at every checkpoint, in Phase 4H workloads and in Phase 5 trials.
5. **A semantic fact model** (P4-002) makes every result carry its provenance, and adds an analysis-host contract so LSP is not the ceiling.
6. **Differentiation features are scheduled only after their foundations** and after their competitor comparison is verified (P4-001): cross-language relations, impacted tests, change impact, architecture rules, history context. See [differentiation](./differentiation.md).
7. **Database tooling is kept as a gated pair** (P4-028, P4-029) with its Phase 5 explorer (P5-011), because the specification marks it as proposed.
8. **Phase 5 follows the Architect specification** and does not repeat Phase 3 work: Phase 3 035 delivers function with the current presentation; Phase 5 restructures the presentation.

## Critical path

```mermaid
flowchart TD
  T[013A to 013E toolchains] --> L[014 to 017 languages]
  L --> R[018 to 039 rest of Phase 3]
  R --> I[P4-002 to 006 fact model and indexes]
  I --> M[P4-007 to 010 project model]
  M --> N[P4-011 to 015 navigation and refactoring]
  N --> X[P4-016 to 034 inspections, frameworks, tools, AI]
  X --> H[P4-040 to 043 reliability, security, acceptance]
  H --> PH[Phase 4H]
  PH --> E[Phase 4E first-party extensions]
  E --> A[Phase 5]
```

- Toolchains block the three new language slices. Starting 014 before 013E would mean building discovery three more times and migrating it later.
- The fact model and index store block almost all of Phase 4. The store choice (P4-003) is the single most consequential technical decision and is made from measurements.
- The project model blocks solution-wide navigation, refactoring, the Phase 5 Project View and impact analysis.
- Optional work (containers, remote, database, executable extensions, architecture views) is late in Phase 4 and cannot delay the path above.
- Phase 4H needs the complete feature set to measure; Phase 5 needs the 4H budgets to hold itself to.
- Phase 4E (first-party extensions) comes after 4H so each extension is measured against the hardened baseline, and before Phase 5 so the polish pass covers the extensions' views. It needs extension management Stages B and C (EM-007 to EM-016) and never depends on an unapproved executable runtime.

## Mandatory review checkpoints

The protocol is in `/next-impl/README.md`. Work stops at each of these until the owner approves. Every phase acceptance (039, P4-043, P4H-017, P4E-900, P5-020, FINAL-001) also requires the phase-end product documentation of [Phase-end product documentation](../development/product-documentation.md) (owner requirement, 2026-12-17).

| Phase | After package | Reviewed |
|---|---|---|
| 3 | 013E | Toolchain subsystem, acquisition security, compatibility matrices |
| 3 | 018, 025, 030, 035, 036, 039 | As already set in the Phase 3 queue |
| 4 | P4-006 | Indexing foundation and store choice |
| 4 | P4-010 | Project model, evaluated build models, lifecycle |
| 4 | P4-015 | Navigation, refactoring transactions, cross-language relations |
| 4 | P4-022 | Inspections, search, framework intelligence; matrices refreshed |
| 4 | P4-027 | Editor, testing, profiling, debugging maturity |
| 4 | P4-034 | Database, differentiation features, AI |
| 4 | P4-043 | Phase 4 acceptance |
| 4H | P4H-008 | Core efficiency experiments |
| 4H | P4H-014 | Security and data-integrity hardening |
| 4H | P4H-017 | Performance assessment and acceptance |
| 4E | P4E-900 | First-party extensions acceptance (more checkpoints may be added as packages arrive) |
| 5 | P5-005 | Design system and workbench frame |
| 5 | P5-011 | Explorer, docks, settings, development tools |
| 5 | P5-017 | Editor, views, onboarding, accessibility |
| 5 | P5-020 | Phase 5 acceptance |
| Final | FINAL-001 | Daily-driver readiness |

## Architectural recommendations

These are proposals. Each becomes a proposed ADR in the package named, and none is decided until the owner accepts it.

| Recommendation | Package | Status |
|---|---|---|
| One shared toolchain service in its own crate, with declarative probes, requirement roles (project and IDE service), a verified catalogue and user-local managed installs | 013A to 013C | Proposed |
| Language implementations in ecosystem crates (`ide-language-api` plus one `ide-lang-*` per ecosystem), statically linked, with Cargo-checked dependency rules; LSP, syntax and structured crates only where justified | 013D, 013E, 014 to 016 | Proposed (ADR 0042); direction endorsed by the owner
| Importing the login-shell environment is opt-in, cached and time-limited; known locations are probed by default | 013A | Proposed; owner decision |
| A semantic fact model with confidence classes and an optional analysis-host contract beyond LSP | P4-002 | Proposed |
| A single persistent index store chosen by measurement, kept in the user cache, rebuilt on corruption | P4-003 | Proposed |
| One indexing coordinator with derived invalidation; indexes accelerate, the unindexed path stays correct | P4-004, P4-005 | Proposed |
| A logical project model filled by providers; evaluated build models only with execution permission, in supervised hosts | P4-007 to P4-009 | Proposed |
| Workspace refactoring transactions with a journal and explicit recovery, since cross-file atomicity is not available | P4-013 | Proposed |
| Host existing analysers and framework language services; write no universal analyser | P4-016, P4-020 | Proposed |
| One credential service on the OS store for all secrets | P4-028, P4H-013 | Proposed |
| Keep the WebView architecture; reassess rendering only as a report | P4H-016 | Superseded: the native workbench is the default desktop IDE and the WebView the browser and cloud foundation ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)); P4H-016 is a confirmation only. No frontend or rendering migration in Phase 4 |

Confirmed decisions that the plan preserves: Rust-first shared core; language-independent infrastructure with providers; authoritative core state and a narrow typed bridge; the native workbench as the default desktop IDE and the WebView frontend as the browser and cloud foundation, both on the same core ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md), which amends ADR 0029); provider-neutral version control ([ADR 0034](../adr/0034-provider-neutral-version-control.md)); advisory performance numbers; AGPL-3.0-or-later.

## Owner decisions needed

| Decision | Needed by |
|---|---|
| Supply the Architect V3 to V3.6 design artefacts, or confirm the specification text is the whole reference | P5-001 |
| Approve or decline database tooling | before P4-028 |
| Which download sources are enabled by default, and who maintains the tool catalogue | 013C |
| Accept ADR 0042 and decide the `ide-structured`, `ide-lsp` and `ide-syntax` outcomes | 013E checkpoint |
| Shell-environment import: opt-in as proposed, or on by default | 013A |
| Which differentiation features proceed after the competitor verification | P4-001 |
| Adopt an analysis host for one ecosystem first, and which | P4-014 |
| Default enablement of each Phase 4E extension; whether to run Phase 4E if no extension ideas are queued | each P4E package; P4H-017 |
| Executable extension runtime after the evaluation (written part now PF-003); separate approval required | P4-036 |
| Formal acceptance of ADRs 0055, 0056 and 0057 (direction approved 2026-12-10) | 013E checkpoint |
| The seven licensing questions (SDK, runtime, grammars, redistribution); no commitment made | owner or counsel, before any SDK |
| An external AI agent or tool protocol; a remote transport | separate approval, each with its own ADR |
| Remote development architecture; whether to build a WSL or SSH slice (remote Kubernetes API connections were decided separately on 2026-12-19 and do not wait for it: [Phase 4E](./phase-4e.md#owner-decisions)) | P4-039 |
| Access to physical Windows, macOS and Linux machines for validation and benchmarks | 013E onward; essential for P4H-003 and P5-017 |
| Raise the 64 MiB document limit to benchmark up to 100 MB | None: P4H-005 is superseded, and no measurement asked for a higher limit |
| Allocator, binary transport and view-cache adoption after the experiments | P4H checkpoints |
| Distribution: installers, signing, notarisation, updates, channels | after P4H-015; separate approval |
| Whether any third-party tool is bundled in Sorite's archives | Phase 3 038, P5-019 |
| Dependabot findings in the reference hosts' lockfiles (open since Phase 3 001) | any time |

## Risks

| Risk | Effect | Mitigation |
|---|---|---|
| The programme is large: 86 new packages plus 27 remaining in Phase 3 | Long delivery; drift | Checkpoints; optional work late; P2 items can be deferred by the owner at any checkpoint |
| No physical-hardware evidence | Performance, IME, accessibility and DPI claims stay unverified | Benchmark kit and manual protocols prepared; results labelled honestly |
| Tool licences forbid download or redistribution | Some tools stay discover-only | Licence review per catalogue entry; guided manual install |
| Language servers limit depth (refactorings, frameworks, Razor) | Gaps against established IDEs | Analysis-host contract; matrices state gaps plainly |
| Index store cost on large repositories | Memory and disk growth | Measured choice, budgets, opt-out, rebuild |
| Evaluated build models execute project code | Security exposure | Execution permission, supervised hosts, sentinels in tests |
| Approximate analyses (impact, dead code, cross-language) are noisy | Loss of trust | Confidence labels, measured precision, experimental flags |
| Phase 5 redesign regresses resource budgets or accessibility | Daily-driver quality | Baseline before, verification package after, visual and accessibility tests |
| Two threads work on one branch | Conflicts | Pull before commit; planning commits touch only queue and docs |

## Deferred to the post-Phase 5 backlog

Listed with reasons in the [backlog](./backlog.md#after-phase-5): embedding-based natural-language code search, a remote core agent for remote file editing, cloud resource tooling (Kubernetes moved to Phase 4E), additional VCS providers, an extension marketplace, collaborative editing, visual designers, notebook support, mobile and web targets, team analytics, automatic updates and crash-report upload, additional languages, and broader database engines and data editing.

## Documents kept alongside the queue

| Subject | Page |
|---|---|
| Architecture | [architecture](../architecture.md) and its sub-pages; [toolchains](../architecture/toolchains.md) (proposed) |
| Phase requirements | [Phase 3](./phase-3.md), [Phase 4](./phase-4.md), [Phase 4H](./phase-4h.md), [Phase 4E](./phase-4e.md), [Phase 5](./phase-5.md) |
| Decisions | [ADR index](../adr/index.md); new ADRs take the next free number when written |
| Order and dependencies | this page and `/next-impl/README.md` |
| Validation ledgers | [Phase 3](./phase-3-validation.md); Phase 4, 4H, 4E and 5 ledgers are created by each phase's first package |
| Performance baselines and method | [performance](../performance.md), [benchmarking](../development/benchmarking.md) |
| Language compatibility | [language compatibility](./language-compatibility.md) |
| Known limitations | [limitations](./limitations.md) |
| Risks and backlog | this page; [backlog](./backlog.md) |

## Amendment 2026-12-23: adaptive hybrid intelligence

[Adaptive hybrid intelligence](../architecture/adaptive-hybrid-intelligence.md) is integrated into existing Phase 4, 4H and 5 packages; no new phase or upstream fork.
