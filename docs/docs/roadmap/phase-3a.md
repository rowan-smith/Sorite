---
title: Phase 3A, platform foundations (proposed)
sidebar_label: Phase 3A (platform foundations)
---

# Phase 3A: platform foundations

:::info[Status: proposed, not started]

A plan for owner review. No package has begun and none may begin before the owner approves it. Specification: [platform foundations](../architecture/platform/overview.md). Queue: `/next-impl/platform-foundations/`.

:::

Phase 3A makes Sorite's core extensible from the inside: shared contract types, typed registries that first-party features use, core events, one access model, and subsystem ownership. It adds no user-facing feature. It runs in three stages inside Phase 3 so that the roughly sixty packages still queued, and the native frontend queue approved in direction with ADR 0044, build on the foundations instead of needing rework.

## Sources

| Source | Commit |
|---|---|
| Phase 3 working branch `claude/project-thread-yyz7ay` | `60f625a` (Phase 3 013A, second commit) |
| Audit pin | `31db36c` |
| Native frontend plan | `ada8ea8`, merged into the working branch at `e37d5bc` (ADR 0044 as amended, queue NF-001 to NF-029) |
| Planning branch | `claude/project-thread-1mmru4` (the Phase 3 head merged in) |

## Packages and order

```mermaid
flowchart TD
  subgraph A[Stage A: before 013D]
    P1[PF-001 baseline and reconciliation]
    P2[PF-002 ide-contracts]
    P3[PF-003 runtime evaluation, written]
  end
  D[013D and 013E, amended]
  subgraph B[Stage B: directly after 013E]
    P4[PF-004 core invalidations]
    P5[PF-005 access and caller]
    P6[PF-006 subsystem ownership]
    P7[PF-007 command handlers]
    P8[PF-008 unified proposals]
    P9[PF-009 capability registry]
    P10[PF-010 presentation registry]
  end
  L[014 to 017 languages]
  subgraph C[Stage C: before 018]
    P11[PF-011 providers, services, targets]
    P12[PF-012 outbound and redaction]
    P13[PF-013 manifest format 4]
    P14[PF-014 declared adapters, if approved]
    P15[PF-015 AI platform]
    P16[PF-016 checkpoint]
  end
  NF[Native frontend NF-007 and NF-008]
  P1 --> P2 --> D --> P4
  P3 -.-> P13
  P4 & P5 --> P6 --> P7 --> P10
  P5 --> P8 --> P9 --> P10
  P6 --> P9
  P4 & P7 & P10 -.-> NF
  P10 --> L
  P6 --> P11 --> P13
  P5 --> P12 --> P15
  P9 --> P15
  P10 --> P13 --> P14
  P13 & P14 & P15 --> P16 --> N[018 onward]
```

| Package | Title | Depends on | Size | Recommendations |
|---|---|---|---|---|
| PF-001 | Baseline, reconciliation and ledger | owner approval | S | R-24, R-26 |
| PF-002 | `ide-contracts` crate | PF-001 | M | R-05 |
| PF-003 | Executable runtime evaluation, SDK requirements and licensing questions (written) | PF-001 | M | R-03 part one, R-15, R-28 |
| PF-004 | Typed invalidation events from the core | PF-002 | M | R-02 |
| PF-005 | Caller identity and access classification | PF-002 | M | R-06 |
| PF-006 | Subsystem ownership and lifecycle | PF-004, PF-005 | L | R-13, R-16, R-23 |
| PF-007 | Command handler registry | PF-005, PF-006 | M | R-01, R-07 |
| PF-008 | Unified plain-data proposals | PF-002, PF-005 | M | R-12 |
| PF-009 | Capability registry: queries, tools, context sources | PF-005, PF-006, PF-008 | L | R-01, R-08, R-22 |
| PF-010 | Presentation registry and declarative views | PF-004, PF-007, PF-009 | L | R-01, R-09 |
| PF-011 | Provider header, supervised services and execution targets | PF-002, PF-006, 013D | M | R-01, R-17, R-19 |
| PF-012 | One outbound client and one redaction module | PF-005, 013C | M | R-18 |
| PF-013 | Manifest format 4: permissions, activation, ranges, ids, settings schema | PF-005, PF-007, PF-010, PF-011 | L | R-10, R-23, R-26, R-27 |
| PF-014 | Declared protocol adapters (gated on the owner's decision) | PF-011, PF-013, 013E | M | R-11 |
| PF-015 | AI platform registries and the interoperability seam | PF-004, PF-009, PF-012 | L | R-20, R-21, R-30, R-31 |
| PF-016 | Phase 3A checkpoint | all | S | all |

Stage A is PF-001 to PF-003, Stage B is PF-004 to PF-010 and Stage C is PF-011 to PF-016. Sizes are rough: S is days, M one to two weeks, L longer. They are estimates.

### Why three stages

- **Stage A is small and has a deadline.** 013D extracts `ide-language-api` and is about to give cancellation and id types a home in a language-named crate. `ide-contracts` must exist first, or those types move twice. PF-003 is a document and can run at any time.
- **Stage B sits directly after the 013E checkpoint.** The owner's approval of ADR 0044 freezes WebView parity work after 013E and lets native frontend foundation work run alongside Phase 3. That queue's workbench model (NF-007) and workspace service boundary (NF-008) consume core events, registered commands, view contributions and the contract types. If Stage B is later, they are built on adapters and rebuilt. Stage B is the part of Phase 3A that the native frontend needs.
- **Stage C sits before 018.** Packages 014 to 017 add ecosystems in their own crates against the language contract. From 018 on, almost every package introduces a new contract, view, command family or AI tool, and by then providers, manifests and the AI registries must exist.
- **Alternative for the owner:** run 014 to 017 before Stage B. The three new languages arrive sooner; the native frontend foundation uses adapters for longer, and the commands and settings of 014 to 017 are converted afterwards.

Each package leaves the repository building and passing its tests, with behaviour unchanged unless its acceptance criteria say otherwise.

## Ownership and coordination with the native frontend queue

The owner approved the direction of ADR 0044 with changes on 2026-12-09 and asked that shared crate changes be coordinated with this review. The two plans divide as follows.

| Subject | Decided by | Built by |
|---|---|---|
| Shapes of shared contracts: ids, cancellation, caller, access classes, invalidations, proposals, execution targets, resource and document identity | This plan (ADRs 0050 to 0058, [interface definitions](../architecture/platform/interfaces.md)) | Phase 3A packages, executed by the Phase 3 queue owner, who owns `ide-core` |
| Every change to `ide-core` and the crates below it | This plan and the Phase 3 queue | Phase 3 queue owner, in PF or Phase 3 packages |
| **What exists**: commands, views, status items, settings, their enablement and data | Core registries (ADR 0051) | Phase 3A (PF-007, PF-009, PF-010) |
| **Where it is**: docks, tabs, focus, layout, per-window state, presentation of events | `ide-workbench` (ADR 0044) | Native frontend queue (NF-007, NF-011) |
| The editor view, rendering, accessibility, input | ADR 0044 | Native frontend queue |
| The workspace service boundary as seen by a frontend, and its remote readiness | Shapes here ([remote development](../architecture/platform/remote.md), ADR 0057); frontend side in ADR 0044 | NF-008 for the frontend side; PF-011 for the core side and the latency and disconnection test target |
| Preview hosts and web panels | Boundary rules in the [security model](../architecture/platform/security-model.md#custom-content-and-preview-surfaces) | NF-021, NF-022; hardening P4H-013 |
| Layered performance budgets | [Budgets by layer](../architecture/platform/performance-budgets.md#budgets-by-layer) | PF-001 (ledger format, core and platform layers); NF-009 (frontend layer) |

Rules:

1. The native frontend queue does not add contract types, events or registries to shared crates. If it needs one that Phase 3A has not yet built, it uses a local adapter marked for removal and names the PF package that replaces it.
2. A Phase 3A package that changes a shape NF-007 or NF-008 already consumes says so in its migration section and is reviewed by both queues.
3. After 013E the WebView workbench and session host receive fixes only. Phase 3A packages keep them building and passing their tests, and convert the session host only where a package removes the thing it depended on (the fingerprinting in PF-004).
4. Phase 2.5 package 014 is closed as superseded (native frontend branch). Phase 5 targets the native frontend.

## Audit recommendation traceability

Disposition is one of: **Immediate** (a decision or document, no product code), **Existing package** (folded into a package already queued), **Phase 3A**, **Deferred**, or **Rejected or superseded**.

| Rec. | Summary | Disposition | Where | Note |
|---|---|---|---|---|
| R-01 | Registration rule for every contribution point | Immediate, then Phase 3A | ADR 0051; PF-007, PF-009, PF-010, PF-011 | Rule also added as one acceptance line to later packages ([below](#proposed-amendments-to-queued-packages)) |
| R-02 | Core emits typed invalidations | Immediate, then Phase 3A | ADR 0052; PF-004 | |
| R-03 | Bring the written runtime evaluation forward | Phase 3A and Existing package | PF-003; P4-036 keeps the prototypes and the decision | P4-036's written comparison is superseded by PF-003 |
| R-04 | ADR 0042 with amendments | Existing package | 013D, 013E | Amended to use `ide-contracts` and remove the language leaks |
| R-05 | One home for shared contract types | Phase 3A | PF-002; ADR 0050 | |
| R-06 | Access classification and caller identity | Phase 3A | PF-005; ADR 0053 | |
| R-07 | Command handler registration | Phase 3A | PF-007 | P5-014 (menus and keymaps) consumes it |
| R-08 | Open AI tool and context registries | Phase 3A and Existing package | PF-009 (mechanism and migration); 036 and P4-033 (new tools and context) | |
| R-09 | Views and status contributions in the core | Phase 3A | PF-010 | P5-005 and P5-013 consume it; the workbench model of ADR 0044 (NF-007) reads it |
| R-10 | Reserve manifest fields | Phase 3A | PF-013; ADR 0055 | P4-035 narrows to install, packaging, diagnostics and the authoring guide |
| R-11 | Declared protocol adapters | Phase 3A, gated | PF-014 | Needs the owner's approval; skipped without it |
| R-12 | Plain-data proposals with file operations | Phase 3A | PF-008; ADR 0058 | P4-013 (refactoring transactions) builds on it |
| R-13 | Subsystem ownership inside the core | Phase 3A | PF-006; ADR 0054 | Remaining subsystems migrate when next changed; P4-040 finishes |
| R-14 | Resolve the 39 proposed ADRs | Immediate (owner) | 013E checkpoint | Now 40 with ADR 0043, plus 0044 on the feasibility branch and 0050 to 0058 here |
| R-15 | SDK licensing question | Immediate (owner or counsel) | Questions in the [security model](../architecture/platform/security-model.md#licensing-questions-for-the-owner-or-counsel); answers feed PF-003 | |
| R-16 | VCS threads on a bounded pool | Phase 3A | PF-006 | |
| R-17 | Extract the service lifecycle policy | Phase 3A | PF-011 | Second user: debug adapters now, declared adapters in PF-014 |
| R-18 | One outbound client, one redaction module | Phase 3A | PF-012 | After 013C, which adds the third client |
| R-19 | Environment allowlist from the launching provider | Existing package | 013D (launch environments from `ide-toolchains`, Existing since 013A); remainder in PF-011 | |
| R-20 | Core owns and polls the AI session | Phase 3A | PF-015 | |
| R-21 | Workflows as data | Phase 3A and Existing package | PF-015 (mechanism, existing eleven); P4-034 (new workflows) | |
| R-22 | Limits and snapshot reads for background callers | Phase 3A | PF-009 | |
| R-23 | Activation events; deferred workers and lookups | Phase 3A | PF-006 (workers, Git lookup); PF-013 (activation) | |
| R-24 | Measure builds before and after the split | Phase 3A and Existing package | PF-001 (baseline); 013D, 013E (after) | |
| R-25 | Generic bridge calls | Superseded | ADR 0044; NF-028 (WebView workbench disposition) | The bridge receives fixes only after 013E and is replaced by an in-process workbench model. Not worth building for a frontend being retired; revisit only if NF-028 keeps the WebView workbench. |
| R-26 | Fix component docs; one naming | Phase 3A and Deferred | PF-001 (documentation); PF-013 (ids to `sorite.*`); application crate and binary names belong to the native frontend queue (NF-001) | |
| R-27 | Richer settings schema and generated settings view | Phase 3A and Existing package | PF-013 (schema); P5-009 (settings hub) | |
| R-28 | Third-party grammars | Deferred | Evaluated in PF-003; decided with P4-035 and P4-036 | Needs a sandboxed grammar form; not chosen |
| R-29 | Chrome theming, icons, typography | Deferred | P5-002 (design tokens and themes), on the presentation registry | Safety-critical chrome stays unthemeable |
| R-30 | AI provider registry keyed by id | Phase 3A | PF-015 | Raised from P3 by the owner's interoperability requirement |
| R-31 | Adapters to external agent and tool protocols | Phase 3A (the seam), Deferred (each adapter) | PF-015; first adapters with 036 or P4-033 under their own ADR | Superseded in priority: now an architectural requirement; protocol still undecided |
| R-32 | Identity, integrity, updates, revocation | Deferred | P4-035 (package integrity); P4H-015 (distribution architecture) | Identity and any registry need separate approval |
| R-33 | Extract `ide-lsp`, `ide-syntax`, `ide-structured` when justified | Deferred | 013D decides `ide-structured`; others when a consumer needs them | As ADR 0042 says |
| R-34 | Debug visualisers and database drivers as provider contracts | Deferred | P4-026; P4-028 and P4-029 (gated on the owner) | Must follow ADR 0051 when built |

**Rejected:** none. **Superseded:** R-25 (by ADR 0044), the priority of R-31 (now a requirement), and part one of P4-036 (by PF-003).

## Reconciliation with the existing plans

Phase 3A adds no feature that another package already plans. Where scopes touch, the table says which package owns what.

| Existing package | Relationship |
|---|---|
| 013B, 013C (in progress) | Unchanged. PF-012 consolidates network clients after 013C lands. |
| 013D, 013E | Amended: build `ide-language-api` on `ide-contracts`; remove the six language leaks; extend the dependency test; record build times. The 013E checkpoint also reviews Stage A and the ADR statuses. |
| 014 to 017 | One line each: commands and settings are registered, not matched (PF-007 precedes them in the recommended order); otherwise unchanged. Core-first, as the native frontend plan already says. |
| 018 run and debug profiles; 019 debugger | Use the command registry, invalidations and the supervised-service policy. |
| 021 artifacts; 026, 027 testing; 028, 029 packages; 031 profiling; 034 documentation; 035 templates and desktop | Each introduces its contract with a provider trait and registry, registers views through the presentation registry and emits invalidations. |
| 030 resource monitor | Reads the per-origin observability counters from the registries. |
| 036 AI expansion | Keeps all its new tools, context and workflows. The registry mechanism and migration of the existing tools move to PF-009 and PF-015, so 036 only adds entries. |
| 037 hosted Git | An integration provider under ADR 0051; network through the single client. |
| P4-013 refactoring transactions | Builds on the unified proposal (PF-008). |
| P4-033, P4-034 repository-aware AI | Add context sources and workflows as registry entries. |
| P4-035 extension API maturity | Narrowed to: local package install and removal, integrity, the diagnostics view, the authoring guide, the `sorite-ext` validation command. Manifest format, activation and permissions come from PF-013. |
| P4-036 executable runtime | Becomes measured prototypes and the owner's decision, using the requirements and measurement plan from PF-003. |
| P4-038 containers; P4-039 remote | Use `ExecutionTarget` and the role split of ADR 0057. P4-039 still makes the architecture decision. |
| P4-040 reliability | Finishes migrating remaining subsystems to the ownership rule. |
| P4-041 security review | Reviews the access model against the threats in the security model. |
| P4H-005 bridge and IPC | R-25 is no longer placed here (superseded). The package's own scope is for the native frontend plan to revise. |
| P4H-010 resource governance | Uses the supervised-service policy and per-origin accounting. |
| P4H-013 security hardening | OS sandboxing for whichever runtime was chosen. |
| P4H-015 distribution architecture | Extension identity, updates and revocation, if approved. |
| P5-002 tokens and themes; P5-005 rails and tool windows; P5-009 settings hub; P5-013 tool views and status bar; P5-014 menus and keymaps | Consume the presentation and command registries; Phase 5 becomes design work on registered contributions, not new wiring. |
| NF-001 promote crates and ledger | Owns application crate and binary naming (the rest of R-26). |
| NF-007 workbench model and core events | Consumes PF-004 (events), PF-007 (commands) and PF-010 (views and status items). Does not define them. |
| NF-008 workspace service boundary | Uses `ResourceId`, `DocumentId`, `ExecutionTarget` and the typed errors from PF-002, and the test target from PF-011. |
| NF-009 measurement harness | Frontend layer of the layered budgets; shares the ledger fields defined in PF-001. |
| NF-020 AI views | Presents runs, approvals and proposals from PF-008 and PF-015. Approvals stay native. |
| NF-021 preview host; NF-022 extension contributions and web panels | Render registered contributions (PF-010, PF-013) and apply the boundary rules of the security model. |
| NF-025 security review | Reviews the access model at the frontend boundary together with P4-041. |
| NF-028 WebView workbench disposition | Decides the fate of the bridge; R-25 follows it. |

### Proposed amendments to queued packages

These are proposed wording. **None has been applied**: the queue files belong to work in progress and change only with the owner's approval.

1. **013D:** "`ide-language-api` depends on `ide-contracts` for cancellation, ids and the provider header. Named `ServerConfig` constructors move to their ecosystem crates. The provider contract gains: manifest file names to watch, client-side lens command names, and whether a single file can be debugged; the matching hard-coded lists in `ide-core/src/watch.rs`, `ide-core/src/semantics.rs` and both frontends are removed. Launch environments come from `ide-toolchains`; ecosystem prefixes leave `ide-process`. Record clean and incremental build times for both workspaces before and after."
2. **013E:** "Review Phase 3A Stage A (PF-001 to PF-003). Owner pass over ADR statuses."
3. **Every later package that introduces a capability contract (018, 021, 026, 027, 028, 029, 031, 034, 035, 037 and Phase 4 equivalents):** "The contract has a provider trait and a registry following ADR 0051; the first-party implementation registers through it; a synthetic second registrant is used in tests. Views and status items are registered in the presentation registry. State changes are reported as invalidations (ADR 0052). Commands are registered with handlers. Every provider method declares an access class (ADR 0053)."
4. **036:** "Tools, context sources and workflows are added as registry entries (PF-009, PF-015). The registry mechanism is not part of this package."
5. **P4-035, P4-036, P4-039:** as described in the table above.

## Decisions requested from the owner

| # | Decision | Needed for | Recommendation |
|---|---|---|---|
| 1 | Approve Phase 3A as a queue, and its position: Stage A before 013D, Stage B directly after 013E, Stage C before 018 (alternative: 014 to 017 before Stage B) | Everything | Approve as drawn, because the native frontend foundation consumes Stage B |
| 2 | Accept, amend or reject proposed ADRs 0050 to 0058 | Each package cites one | Accept 0050 to 0054 and 0058 now; 0055 to 0057 at the 013E checkpoint after reading PF-003 |
| 3 | Approve the amendments to queued packages listed above | 013D onward | Approve |
| 4 | Tier 1 declared adapters: may a manifest declare how to start a user-installed language server or debug adapter? | PF-014 | Approve in principle; it opens third-party languages and debuggers without a runtime |
| 5 | Confirm that interoperability with external AI agents and tool protocols is a requirement with the protocol left open | PF-015 | Confirm (already stated by the owner) |
| 6 | Whether debugger control by AI stays excluded | AI platform | Keep excluded |
| 7 | Licensing questions 1 to 7 | PF-003, any SDK | Owner or counsel |
| 8 | Confirm or change the starting budgets B-2 to B-4 once PF-001 reports the baseline | Performance acceptance | Decide after PF-001 |
| 9 | Confirm the division of ownership with the native frontend queue described above, including that Phase 3A packages are executed by the Phase 3 queue owner | Both queues | Confirm |
| 10 | Extension identity, signing, updates, revocation source and any registry | Distribution beyond local packages | Defer; keep the signature field in the package format |
| 11 | Where audit and specification documents live: the audit is in `docs/audits/platform/`, outside the documentation site | Housekeeping | Move the audit under `docs/docs/` or leave it as a dated record |
| 12 | Physical hardware for measurements | PF-001, P4-036 | Already an open item in the remaining roadmap |

## Unresolved questions

| Question | Decided by |
|---|---|
| The executable extension runtime | P4-036, using PF-003 |
| Third-party grammars | With the runtime |
| External AI protocols | The ADR of each adapter |
| Where authoritative documents live with a remote workspace | P4-039 |
| Whether `ide-structured` is extracted | 013D, by measurement |
| Which mechanism gives untrusted extension content an enforceable sandbox on each platform | PF-003 (evaluation), NF-021 and NF-025, P4H-013 |
| Whether Stage B's subsystem migration should cover every subsystem or only three | PF-006 proposes three; the rest move when next changed |
| Whether declarative views need more than six kinds | Real extensions in P4-035 |

## Evidence and ledger

Phase 3A records its evidence in `docs/docs/roadmap/phase-3a-validation.md`, created by PF-001, in the same form as the Phase 3 ledger. No result is recorded there yet.
