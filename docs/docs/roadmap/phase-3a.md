---
title: Phase 3A, platform foundations
sidebar_label: Phase 3A (platform foundations)
---

# Phase 3A: platform foundations

:::info[Standing owner decisions (2026-12-17)]

Recorded in [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md).

**Verification policy.** No intermediate phase is gated on owner-run, manual hardware or physical-machine verification. Those checks (hardware performance, manual accessibility and screen readers, input methods, GPU, scaling, HiDPI and multi-monitor, physical install and launch, manual OS integration, the owner-run kit) are deferred, not waived, to the final Phase 5 production qualification checkpoint (FINAL-000). Automated correctness, security, integration and applicable CI verification stay mandatory and are not weakened.

**Frontend roles.** The native frontend is the default desktop IDE. The WebView frontend is the foundation for the future browser and cloud IDE (its desktop host is not assumed cloud-ready). Both stay maintained, buildable and tested on the same shared core and contracts. No public release is authorised.

:::

:::info[Status: complete; PF-016 checkpoint approved 2026-12-11, extended CI green]

The owner approved Phase 3A on 2026-12-10, accepted ADRs 0050 to 0054 and 0058, and accepted 0055 to 0057 at the 013E checkpoint; Stage B was approved on 2026-12-11. PF-001 to PF-015 are done and the [PF-016 checkpoint](./phase-3a-validation.md#pf-016-phase-3a-checkpoint) compares the result with the baseline. The owner approved it on 2026-12-11 ([decisions](./phase-3a-validation.md#owner-decisions-2026-12-11)): Extended CI passed (run 48718077579), so Phase 3 018 and the dependent native frontend packages proceed. No executable extension runtime, remote transport, external AI protocol or SDK licence may be selected without separate approval. Specification: [platform foundations](../architecture/platform/overview.md). Queue: `/next-impl/platform-foundations/`.

:::

Phase 3A makes Sorite's core extensible from the inside: shared contract types, typed registries that first-party features use, core events, one access model, and subsystem ownership. It adds no user-facing feature. It runs in three stages inside Phase 3 so that the roughly sixty packages still queued, and the native frontend queue approved in direction with ADR 0044, build on the foundations instead of needing rework.

## Sources

| Source | Commit |
|---|---|
| Phase 3 working branch `claude/project-thread-yyz7ay` | `60f625a` (Phase 3 013A, second commit) |
| Audit pin | `31db36c` |
| Native frontend plan | `ada8ea8`, merged into the working branch at `e37d5bc` (ADR 0044 as amended, queue NF-001 to NF-029) |
| Planning branch | `claude/project-thread-1mmru4`, merged into the working branch after approval and then retired |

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
    P6A[PF-006A execution-target foundation]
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
  P4 & P6 --> P6A --> P11
  P4 & P7 & P10 -.-> NF
  P6A -.-> NF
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
| PF-006A | Execution-target foundation and the remote-readiness test target | PF-002, PF-004, PF-006 | S | R-19 (part); owner requirement 1 |
| PF-007 | Command handler registry | PF-005, PF-006 | M | R-01, R-07 |
| PF-008 | Unified plain-data proposals | PF-002, PF-005 | M | R-12 |
| PF-009 | Capability registry: queries, tools, context sources | PF-005, PF-006, PF-008 | L | R-01, R-08, R-22 |
| PF-010 | Presentation registry and declarative views | PF-004, PF-007, PF-009 | L | R-01, R-09 |
| PF-011 | Provider header, supervised services and targets in launch specifications | PF-002, PF-006, PF-006A, 013D | M | R-01, R-17, R-19 |
| PF-012 | One outbound client and one redaction module | PF-005, 013C | M | R-18 |
| PF-013 | Manifest format 4: permissions, activation, ranges, ids, settings schema | PF-005, PF-007, PF-010, PF-011 | L | R-10, R-23, R-26, R-27 |
| PF-014 | Declared protocol adapters (approved by the owner) | PF-011, PF-013, 013E | M | R-11 |
| PF-015 | AI platform registries and the interoperability seam | PF-004, PF-009, PF-012 | L | R-20, R-21, R-30, R-31 |
| PF-016 | Phase 3A checkpoint | all | S | all |

Stage A is PF-001 to PF-003, Stage B is PF-004 to PF-010 including PF-006A, and Stage C is PF-011 to PF-016. Sizes are rough: S is days, M one to two weeks, L longer. They are estimates.

### Why three stages

- **Stage A is small and has a deadline.** 013D extracts `ide-language-api` and is about to give cancellation and id types a home in a language-named crate. `ide-contracts` must exist first, or those types move twice. PF-003 is a document and can run at any time.
- **Stage B sits directly after the 013E checkpoint.** The owner's approval of ADR 0044 freezes WebView parity work after 013E and lets native frontend foundation work run alongside Phase 3. That queue's workbench model (NF-007) and workspace service boundary (NF-008) consume core events, registered commands, view contributions and the contract types. If Stage B is later, they are built on adapters and rebuilt. Stage B is the part of Phase 3A that the native frontend needs.
- **Stage C sits before 018.** Packages 014 to 017 add ecosystems in their own crates against the language contract. From 018 on, almost every package introduces a new contract, view, command family or AI tool, and by then providers, manifests and the AI registries must exist.
- The owner approved this sequencing on 2026-12-10. The alternative considered (014 to 017 before Stage B) was not chosen.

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
| The workspace service boundary as seen by a frontend, and its remote readiness | Shapes here ([remote development](../architecture/platform/remote.md), ADR 0057); frontend side in ADR 0044 | NF-008 for the frontend side; PF-006A for the core side and the latency and disconnection test target |
| Execution-target types, typed disconnection errors, resynchronisation and the latency and disconnection test target | This plan (ADR 0057) | PF-006A, brought forward into Stage B so NF-008 builds on it. NF-008 defines no target, identity or error type of its own; before PF-006A exists it uses a local stand-in that implements the PF-002 types |
| Preview hosts and web panels | Boundary rules in the [security model](../architecture/platform/security-model.md#custom-content-and-preview-surfaces) | NF-021, NF-022; hardening P4H-013 |
| Layered performance budgets | [Budgets by layer](../architecture/platform/performance-budgets.md#budgets-by-layer) | PF-001 (ledger format, core and platform layers); NF-009 (frontend layer) |

Rules:

1. The native frontend queue does not add contract types, events or registries to shared crates. If it needs one that Phase 3A has not yet built, it uses a local adapter marked for removal and names the PF package that replaces it.
2. A Phase 3A package that changes a shape NF-007 or NF-008 already consumes says so in its migration section and is reviewed by both queues.
3. After 013E the WebView workbench and session host receive fixes only. Phase 3A packages keep them building and passing their tests, and convert the session host only where a package removes the thing it depended on (the fingerprinting in PF-004).
4. Phase 2.5 package 014 is closed as superseded (native frontend branch). Phase 5 targets the native frontend.

## Audit recommendation traceability

The last column is the checkpoint review in [PF-016](./phase-3a-validation.md#pf-016-phase-3a-checkpoint): done, moved (with the package that now owns it) or still open.

Disposition is one of: **Immediate** (a decision or document, no product code), **Existing package** (folded into a package already queued), **Phase 3A**, **Deferred**, or **Rejected or superseded**.

| Rec. | Summary | Disposition | Where | Note | Status at PF-016 (2026-12-11) |
|---|---|---|---|---|---|
| R-01 | Registration rule for every contribution point | Immediate, then Phase 3A | ADR 0051; PF-007, PF-009, PF-010, PF-011 | Rule also added as one acceptance line to later packages ([below](#amendments-to-queued-packages-approved-and-applied)) | Done: commands, capabilities, presentation, services, manifests and adapters register through one rule ([PF-007](./phase-3a-validation.md#pf-007-command-handler-registry) to [PF-014](./phase-3a-validation.md#pf-014-declared-protocol-adapters)) |
| R-02 | Core emits typed invalidations | Immediate, then Phase 3A | ADR 0052; PF-004 | | Done ([PF-004](./phase-3a-validation.md#pf-004-typed-invalidation-events-from-the-core), PF-011). Remaining per-document reporters moved to P4-040 |
| R-03 | Bring the written runtime evaluation forward | Phase 3A and Existing package | PF-003; P4-036 keeps the prototypes and the decision | P4-036's written comparison is superseded by PF-003 | Done as writing (PF-003). Prototypes and the decision stay in P4-036 |
| R-04 | ADR 0042 with amendments | Existing package | 013D, 013E | Amended to use `ide-contracts` and remove the language leaks | Done (013D, 013E); ADR 0042 accepted at 013E |
| R-05 | One home for shared contract types | Phase 3A | PF-002; ADR 0050 | | Done (PF-002) |
| R-06 | Access classification and caller identity | Phase 3A | PF-005; ADR 0053 | | Done (PF-005) |
| R-07 | Command handler registration | Phase 3A | PF-007 | P5-014 (menus and keymaps) consumes it | Done (PF-007) |
| R-08 | Open AI tool and context registries | Phase 3A and Existing package | PF-009 (mechanism and migration); 036 and P4-033 (new tools and context) | | Mechanism done (PF-009). New tools and context sources still open in 036 and P4-033 |
| R-09 | Views and status contributions in the core | Phase 3A | PF-010 | P5-005 and P5-013 consume it; the workbench model of ADR 0044 (NF-007) reads it | Done (PF-010). Manifest-declared views moved to P4-035 |
| R-10 | Reserve manifest fields | Phase 3A | PF-013; ADR 0055 | P4-035 narrows to install, packaging, diagnostics and the authoring guide | Done (PF-013) |
| R-11 | Declared protocol adapters | Phase 3A | PF-014 | Approved by the owner on 2026-12-10 with the rules in ADR 0055 | Done (PF-014) |
| R-12 | Plain-data proposals with file operations | Phase 3A | PF-008; ADR 0058 | P4-013 (refactoring transactions) builds on it | Done (PF-008). Recoverable deletion and full rollback are backlog requirements (Stage B decision 3) |
| R-13 | Subsystem ownership inside the core | Phase 3A | PF-006; ADR 0054 | Remaining subsystems migrate when next changed; P4-040 finishes | Partly done (PF-006: version control, tasks, terminals). The rest moved to P4-040 |
| R-14 | Resolve the 39 proposed ADRs | Immediate (owner) | 013E checkpoint | Now 40 with ADR 0043, plus 0044 on the feasibility branch and 0050 to 0058 here | Done: decided at the 013E checkpoint and the Stage B checkpoint |
| R-15 | SDK licensing question | Immediate (owner or counsel) | Questions in the [security model](../architecture/platform/security-model.md#licensing-questions-for-the-owner-or-counsel); answers feed PF-003 | | Still open (owner or counsel) |
| R-16 | VCS threads on a bounded pool | Phase 3A | PF-006 | | Done (PF-006) |
| R-17 | Extract the service lifecycle policy | Phase 3A | PF-011 | Second user: debug adapters now, declared adapters in PF-014 | Done (PF-011) |
| R-18 | One outbound client, one redaction module | Phase 3A | PF-012 | After 013C, which adds the third client | Done (PF-012) |
| R-19 | Environment allowlist from the launching provider | Existing package | 013D (launch environments from `ide-toolchains`, Existing since 013A); remainder in PF-011 | | Done (013D, PF-011) |
| R-20 | Core owns and polls the AI session | Phase 3A | PF-015 | | Done (PF-015) |
| R-21 | Workflows as data | Phase 3A and Existing package | PF-015 (mechanism, existing eleven); P4-034 (new workflows) | | Mechanism done (PF-015). New workflows still open in P4-034 |
| R-22 | Limits and snapshot reads for background callers | Phase 3A | PF-009 | | Done (PF-009) |
| R-23 | Activation events; deferred workers and lookups | Phase 3A | PF-006 (workers, Git lookup); PF-013 (activation) | | Done (PF-006, PF-013) |
| R-24 | Measure builds before and after the split | Phase 3A and Existing package | PF-001 (baseline); 013D, 013E (after) | | Done: PF-001, 013D and 013E, re-measured in [PF-016](./phase-3a-validation.md#pf-016-phase-3a-checkpoint) |
| R-25 | Generic bridge calls | Superseded | ADR 0044; NF-028 (WebView workbench disposition) | The bridge receives fixes only after 013E and is replaced by an in-process workbench model. Not worth building for a frontend being retired; revisit only if NF-028 keeps the WebView workbench. | Superseded |
| R-26 | Fix component docs; one naming | Phase 3A and Deferred | PF-001 (documentation); PF-013 (ids to `sorite.*`); application crate and binary names belong to the native frontend queue (NF-001) | | Done for documentation and ids (PF-001, PF-013). Application crate and binary names moved to NF-001 |
| R-27 | Richer settings schema and generated settings view | Phase 3A and Existing package | PF-013 (schema); P5-009 (settings hub) | | Schema done (PF-013). The generated settings view moved to P5-009 |
| R-28 | Third-party grammars | Deferred | Evaluated in PF-003; decided with P4-035 and P4-036 | Needs a sandboxed grammar form; not chosen | Deferred |
| R-29 | Chrome theming, icons, typography | Deferred | P5-002 (design tokens and themes), on the presentation registry | Safety-critical chrome stays unthemeable | Deferred |
| R-30 | AI provider registry keyed by id | Phase 3A | PF-015 | Raised from P3 by the owner's interoperability requirement | Done (PF-015) |
| R-31 | Adapters to external agent and tool protocols | Phase 3A (the seam), Deferred (each adapter) | PF-015; first adapters with 036 or P4-033 under their own ADR | Superseded in priority: now an architectural requirement; protocol still undecided | Seam done (PF-015). Each adapter still deferred and gated on the owner |
| R-32 | Identity, integrity, updates, revocation | Deferred | P4-035 (package integrity); P4H-015 (distribution architecture) | Identity and any registry need separate approval | Deferred |
| R-33 | Extract `ide-lsp`, `ide-syntax`, `ide-structured` when justified | Deferred | 013D decides `ide-structured`; others when a consumer needs them | As ADR 0042 says | Decided at 013D: nothing extracted until a consumer needs it |
| R-34 | Debug visualisers and database drivers as provider contracts | Deferred | P4-026; P4-028 and P4-029 (gated on the owner) | Must follow ADR 0051 when built | Deferred |

**Rejected:** none. **Superseded:** R-25 (by ADR 0044), the priority of R-31 (now a requirement), and part one of P4-036 (by PF-003).

## Reconciliation with the existing plans

Phase 3A adds no feature that another package already plans. Where scopes touch, the table says which package owns what.

| Existing package | Relationship |
|---|---|
| 013B, 013C (done) | Unchanged. PF-012 consolidates network clients now that 013C has landed. |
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
| NF-008 workspace service boundary | Uses `ResourceId`, `DocumentId`, `ExecutionTarget` and the typed errors from PF-002, and the test target from PF-006A. Amended to say so. |
| NF-009 measurement harness | Frontend layer of the layered budgets; shares the ledger fields defined in PF-001. |
| NF-020 AI views | Presents runs, approvals and proposals from PF-008 and PF-015. Approvals stay native. |
| NF-021 preview host; NF-022 extension contributions and web panels | Render registered contributions (PF-010, PF-013) and apply the boundary rules of the security model. |
| NF-025 security review | Reviews the access model at the frontend boundary together with P4-041. |
| NF-028 WebView workbench disposition | Decides the fate of the bridge; R-25 follows it. |

### Amendments to queued packages (approved and applied)

The owner approved these on 2026-12-10. Each affected file now carries a section headed "Amendment 2026-12-10: platform foundations".

| Files | Amendment |
|---|---|
| `/next-impl/README.md` | Phase 3A is in the master order, interleaved with Phase 3 in three stages, with its checkpoints. |
| `/next-impl/phase-3/README.md` | Interleaving positions and the rule for packages that introduce a contract. |
| Phase 3 013D | `ide-language-api` builds on `ide-contracts`; the language leaks the audit found are removed; build times recorded. Requires PF-001 and PF-002. |
| Phase 3 013E | Also reviews Stage A and decides the formal acceptance of ADRs 0055 to 0057; owner pass over ADR statuses. |
| Phase 3 014 to 017 | Commands and settings are registered, not matched. |
| Phase 3 018, 019, 021, 026 to 029, 031, 034, 035, 037 | The contract rule: provider trait and registry, first-party registration, synthetic second registrant, registered views, invalidations, declared access class. |
| Phase 3 030 | Reads the per-origin counters of the registries. |
| Phase 3 036 | Adds tools, context and workflows as registry entries; the mechanism is PF-009 and PF-015. |
| P4-013, P4-026, P4-028, P4-029, P4-033, P4-034, P4-038, P4-040, P4-041 | Build on the unified proposal, the registries, execution targets, subsystem ownership and the access model respectively. |
| P4-035 | Narrowed to installation, packaging, integrity, diagnostics and the authoring guide; installation identity and provenance per ADR 0055. |
| P4-036 | Measured prototypes and the owner's decision, using PF-003. No selection without separate approval. |
| P4-039 | Uses ADR 0057; pending local edits are already settled; decides persistence, synchronisation, conflict resolution and authority. |
| P4H-010, P4H-013, P4H-015 | Supervised-service policy and accounting; OS sandboxing of the preview host and any runtime; identity, signing and revocation if approved. |
| P5-002, P5-005, P5-009, P5-013, P5-014 | Consume the presentation and command registries. |
| NF-007, NF-008, NF-020, NF-021, NF-022, NF-025 | Consume the named PF packages and define no shared contract of their own. |

## Owner approval and requirements

Recorded from the owner's message of 2026-12-10.

### Decisions

| # | Decision | Outcome |
|---|---|---|
| 1 | Phase 3A as a queue and its position | **Approved**, with the recommended sequencing |
| 2 | ADRs 0050 to 0058 | **0050 to 0054 and 0058 accepted** with clarifications. **0055 to 0057: direction approved**, formal acceptance at the 013E checkpoint |
| 3 | Amendments to the roadmap and queued packages, and the master order | **Approved** and applied |
| 4 | Tier 1 manifest-declared adapters for user-installed language servers and debug adapters | **Approved**, with requirement 7 |
| 5 | External AI agent and tool protocol interoperability | **Confirmed as an architectural requirement**; no protocol selected |
| 6 | AI control of the debugger | **Stays excluded** for now |
| 7 | Licensing questions 1 to 7 | **Recorded for later review**; no commitment |
| 8 | Budgets B-2 to B-4 | **Provisional** until PF-001 establishes the baseline |
| 9 | Execution and ownership | **Confirmed**: the Phase 3 queue owner executes Phase 3A and owns changes to shared core crates |
| 10 | Extension marketplace, distribution, signing and revocation | **Deferred** |
| 11 | The audit's location | **Retained** as a dated historical record in `docs/audits/platform/` |
| 12 | Physical hardware | Unavailability **does not block** implementation; pending verification is recorded honestly |

Still requiring separate approval: an executable extension runtime, a remote transport, an external AI protocol, an SDK licence, marketplace operation, production signing and runtime licence exceptions (restated at the Stage B checkpoint below).

### Stage B checkpoint (2026-12-11)

The owner approved Stage B (PF-004 to PF-010), subject to green extended CI and these requirements.

| # | Decision | Where it is recorded |
|---|---|---|
| 1 | **Accepted as delivered**: the contract, access-control, subsystem, execution-target, command, proposal, capability and presentation architectures | ADRs 0050 to 0054, 0057, 0058; ledger PF-002 to PF-010 |
| 2 | **Verify that contributed views cannot use user permissions beyond their contributor's grants** | Done: a view's data is asked for as its contributor (`contributor_caller`); test `a_contributed_view_gets_only_its_contributors_grants`. ADR 0051; ledger PF-010 |
| 3 | **Recoverable file deletion and complete rollback are requirements** before destructive extension proposals or mature cross-project refactoring | ADR 0058; [backlog](./backlog.md) |
| 4 | **Remaining invalidation and subsystem migrations accepted** as documented, with toolchain and output-channel invalidations in PF-011 | ADR 0052; PF-011 |
| 5 | **Independently distributed open-source and proprietary extensions** stay a design objective, subject to legal review | ADR 0055 |
| 6 | **A permissively licensed public SDK with generated bindings is preferred**; no final SDK licence is selected without separate approval | ADR 0055 |
| 7 | **The existing contributor agreement** stays for first-party repository contributions | ADR 0055 |
| 8 | **Bundled third-party components need provenance, licensing, integrity and redistribution records** | ADR 0055; [backlog](./backlog.md) |
| 9 | **P4-036 prototype candidates**: WebAssembly, supervised processes and the optional isolated WebAssembly host. No executable runtime is selected or added | ADR 0055; P4-036 |
| 10 | **Untrusted executable extensions need enforceable containment** on every platform where they are supported | ADR 0055; [security model](../architecture/platform/security-model.md) |
| 11 | **Still separately gated**: marketplace operation, production signing, runtime licence exceptions, remote transport and external AI protocols | This page; ADRs 0055 to 0057 |

The licensing questions in the [security model](../architecture/platform/security-model.md#licensing-questions-for-the-owner-or-counsel) **remain open** for the owner or counsel. Decisions 5 to 7 state preferences and objectives; none of them answers a legal question.

### Architectural requirements and where each is met

| # | Requirement | Where |
|---|---|---|
| 1 | Reconcile NF-008 with PF-011 without duplicate abstractions | The execution-target foundation is brought forward as **PF-006A** in Stage B. NF-008 is amended to build on it and to define no target, identity or error type. ADR 0057. |
| 2 | Caller identity, origin and access class are established by the trusted host and survive nested calls, delegated commands and first-party handlers; confused-deputy and privilege-escalation tests | ADR 0053 clarifications; [shared contracts](../architecture/platform/shared-contracts.md#who-establishes-identity-and-how-it-survives-nesting); `CallContext` in interface definitions; PF-005, and PF-007, PF-009 and PF-015 for their paths |
| 3 | Proposals define ordering, partial failure, rollback where possible, journalling and recovery, and claim no atomicity the filesystem cannot give | ADR 0058 clarifications; shared contracts; PF-008 |
| 4 | `ide-contracts` stays a minimal leaf; runtime objects are distinct from serialisable types; internal types are not public contracts | ADR 0050 clarifications; [crates](../architecture/platform/crates.md); PF-002 |
| 5 | Reconcile ADR 0044 with ADR 0057: pending local edits are immediately responsive and authoritative; the rest stays with P4-039 | ADR 0057; [remote development](../architecture/platform/remote.md#what-is-settled-pending-local-edits); PF-006A; P4-039 amendment |
| 6 | One security model for custom extension WebViews; an enforceable boundary; containment never weakened for an embedding limitation | [Security model](../architecture/platform/security-model.md#custom-content-and-preview-surfaces); ADR 0055; NF-021, NF-022 and NF-025 amendments |
| 7 | Tier 1 adapters: trusted toolchain resolution, structured arguments, explicit consent and trust, disclosure of real privileges, reauthorisation on material change | ADR 0055; [extension platform](../architecture/platform/extension-platform.md#tier-1-declared-adapters-approved); PF-014 |
| 8 | Permissions attach to verified installation identity and provenance; no inheritance of grants by an unrelated package | ADR 0055; [extension platform](../architecture/platform/extension-platform.md#installation-identity-and-provenance); `InstallId` in interface definitions; PF-013; P4-035 amendment |
| 9 | Bounded event delivery, reliable resynchronisation after overflow, revision-aware results; nothing contributed blocks typing or rendering | ADR 0051 and 0052 clarifications; shared contracts; PF-004, PF-007, PF-009, PF-015 |
| 10 | The ecosystem should accommodate open-source and proprietary extensions and a separately usable SDK where legally appropriate, as an objective and not a commitment; record the seven licensing questions | ADR 0055; [extension platform](../architecture/platform/extension-platform.md#ecosystem-objective); security model; PF-003 |
| 11 | Phase 3A does not supersede the separate investigation into language-service memory, persistent semantic intelligence, indexing, background resource coordination and allocation efficiency | [Overview](../architecture/platform/overview.md#what-this-plan-does-not-cover); performance budgets; ADR 0054; PF-001, PF-006 and PF-016 non-goals |

## Unresolved questions

| Question | Decided by |
|---|---|
| The executable extension runtime | P4-036, using PF-003; prototype candidates approved at the Stage B checkpoint: WebAssembly, supervised processes, the optional isolated WebAssembly host |
| Third-party grammars | With the runtime |
| External AI protocols | The ADR of each adapter |
| Where authoritative documents live with a remote workspace | P4-039 |
| Whether `ide-structured` is extracted | 013D, by measurement |
| Which mechanism gives untrusted extension content an enforceable sandbox on each platform | PF-003 (evaluation), NF-021 and NF-025, P4H-013 |
| Whether Stage B's subsystem migration should cover every subsystem or only three | PF-006 proposes three; the rest move when next changed |
| Whether declarative views need more than six kinds | Real extensions in P4-035 |

## Evidence and ledger

Phase 3A records its evidence in the [Phase 3A validation ledger](./phase-3a-validation.md), created by PF-001, in the same form as the Phase 3 ledger. It holds the baseline that budgets B-1 to B-9 are compared with.
