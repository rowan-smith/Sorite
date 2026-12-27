---
title: Phase 4 — Deep language intelligence
---

# Sorite — Phase 4: deep language intelligence and production maturity

:::info[Standing owner decisions (2026-12-17)]

Recorded in [ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md).

**Verification policy.** No intermediate phase is gated on owner-run, manual hardware or physical-machine verification. Those checks (hardware performance, manual accessibility and screen readers, input methods, GPU, scaling, HiDPI and multi-monitor, physical install and launch, manual OS integration, the owner-run kit) are deferred, not waived, to the final Phase 5 production qualification checkpoint (FINAL-000). Automated correctness, security, integration and applicable CI verification stay mandatory and are not weakened.

**Frontend roles.** The native frontend is the default desktop IDE. The WebView frontend is the foundation for the future browser and cloud IDE (its desktop host is not assumed cloud-ready). Both stay maintained, buildable and tested on the same shared core and contracts. No public release is authorised.

:::

Status: **accepted by the owner on 2026-12-27**, with named parts kept open ([report](./phase-4-validation.md#p4-043), [decision](./phase-4-validation.md#p4-043-owner)). Requested by the owner on 2026-12-09 and authorised on 2026-12-18, after [Phase 3](./phase-3.md) was accepted and squash-merged into `main` (`b2cf944c`). The work queue is `/next-impl/phase-4/`; evidence is in the [Phase 4 ledger](./phase-4-validation.md). The overall order is in the [remaining roadmap](./remaining-roadmap.md).

## Objective

Move Sorite from understanding single documents to understanding whole workspaces: persistent incremental indexing, a logical project model, solution-wide navigation and refactoring, inspections, framework intelligence, mature testing, profiling and debugging, repository-aware AI, a stable extension model and dependable long sessions.

## Principles

- The Rust core stays authoritative. The native workbench is the default desktop IDE; the WebView frontend (Tauri, Wry, React, CodeMirror) is the foundation for the future browser and cloud IDE. Both consume the same core and contracts, and Phase 4 makes no frontend or rendering migration ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)).
- Shared infrastructure is language-independent; language modules supply semantics. There is one architecture for all languages.
- Language servers and compiler-backed providers remain authoritative for semantics. Sorite coordinates them and does not rebuild their models. LSP is one source, not a ceiling: a provider may expose more through a versioned analysis-host contract (P4-002).
- Every result says whether it is authoritative, derived, approximate or textual.
- Incremental work, lazy activation, bounded memory, queues and caches, cancellation, and no polling.
- Workspace trust, permissions, sandbox and CSP are never weakened.

## Owner authorisation (2026-12-18) {#authorisation}

Rowan authorised Phase 4 on 2026-12-18 with standing requirements for every package; the full text is in the queue README (`/next-impl/phase-4/README.md`, amendment 2026-12-18). In short:

- **Instant interaction, progressive intelligence.** Editing never waits on discovery, indexing, restore or language servers. Persistent, incrementally invalidated indexes, prioritised by the active document and project. Explicit ready, partial, stale and unavailable states; unsafe actions on incomplete information are refused. Bounded queues and caches with cancellation and backpressure; background work never starves interaction. The splash shows only for genuinely slow starts.
- **Performance baseline first.** A reproducible Phase 3 baseline (startup, first frame, editable document, semantic readiness, process-tree memory, CPU, latency, large and polyglot workspaces, language services, reclamation, long sessions) before substantial work, and later changes measured against it. Advisory, never a gate; never at the cost of correctness or security.
- **Intelligence correctness.** Contracts for authority, provenance, confidence and freshness (P4-002). Compiler facts, provider information, syntactic approximations, textual matches and AI hypotheses stay distinguishable, and consumers share one intelligence infrastructure.
- **Frontends.** Native workbench by default; WebView as the browser and cloud foundation; no frontend migration.

## Requirements and where they are planned

The numbers are the sections of the owner's Phase 4 specification.

| Spec section | Requirement area | Packages |
|---|---|---|
| 3 | Persistent incremental indexing: coordinator, index types, semantic ownership, resource management | P4-002 to P4-006 |
| 4 | Workspace and project intelligence: logical model, language project models, lifecycle | P4-007 to P4-010 |
| 5 | Solution-wide semantic navigation | P4-011, P4-012 |
| 6 | Solution-wide refactoring: operations, safety, cross-language | P4-013 to P4-015 |
| 7 | Code analysis and inspections | P4-016, P4-017 |
| 8 | Framework-specific intelligence | P4-020 to P4-022 |
| 9 | Advanced editor capabilities | P4-023 (remainder after Phase 3 011 and 012) |
| 10 | Search and structural discovery | P4-005, P4-018, P4-019 |
| 11 | Testing and profiling maturity | P4-024, P4-025 |
| 12 | Debugging and predictive intelligence | P4-026, P4-027 |
| 13 | Database tooling (proposed; needs owner approval) | P4-028, P4-029 |
| 14 | Repository-aware AI | P4-033, P4-034 |
| 15 | Extension architecture maturity | P4-035, P4-036 |
| 16 | Toolchain and environment management | Phase 3 013A to 013E (brought forward), P4-037 |
| 17 | Advanced workflows: containers, remote | P4-038, P4-039 |
| 18 | Reliability and production maturity | P4-040 |
| 19 | Security and privacy | P4-041 |
| 20 | Performance measurement | every package; assessed in P4-043, optimised in [Phase 4H](./phase-4h.md) |
| 21 | Cross-platform validation | P4-042 |
| 22 to 24, 26 | Planning, workflow, deliverables, completion | P4-001, P4-043 |
| Owner brief, section 6 | Differentiation: impact analysis, architecture views, history context | P4-015, P4-024, P4-030 to P4-032; see [differentiation](./differentiation.md) |

:::info Appearance packs (ADR 0065, accepted 2026-12-11)
P4-035 delivers third-party appearance packs (format 5, SVG pipeline) on the classification contract that NF-R11 provides earlier, and P4-002, P4-007, P4-020 to P4-022 and P4-028 publish classification keys. See the [appearance packs plan](./appearance-packs.md) for the order of work.
:::

## Packages

The status column is the [P4-001 trace](./phase-4-validation.md#p4-001-trace) of what Phase 3 already delivered: partial means a package builds on delivered parts.

| Package | Title | Priority | Outcome | Status |
|---|---|---|---|---|
| P4-001 | Phase 3 reconciliation, architecture review and dogfooding corpus | P0 | Establish exactly what Phase 3 delivered, reconcile every Phase 4 requirement against it, and set up the real-repository corpus that every later package and checkpoint validates against. | Done |
| P4-002 | Semantic fact model: authoritative and approximate knowledge | P0 | Define one contract for what Sorite knows about code, so that every consumer can tell a compiler-backed fact from a syntactic or textual approximation, and so that LSP is one source among several rather than the ceiling. | Done (P4-002; ADR 0099 accepted) |
| P4-003 | Persistent index store, schema versioning and corruption recovery | P0 | Choose and integrate a persistent, workspace-specific store for indexes, with schema versions, migration, bounded memory and safe recovery from interruption or corruption. | Done (P4-003; ADR 0100 accepted) |
| P4-004 | Indexing coordinator: scheduling, invalidation, recovery and status | P0 | Run all indexing through one coordinator that prioritises interactive work, updates incrementally from edits and filesystem events, survives interruption, and reports progress. | Done (P4-004; ADR 0101 accepted) |
| P4-005 | File, path and text search indexes | P1 | Make file lookup and text search fast in large repositories by indexing file names, paths and text, while keeping the unindexed scan as the correct fallback. | Done |
| P4-006 | Symbol, declaration and reference indexes **(checkpoint)** | P0 | Provide workspace-wide symbol and declaration lookup without a running language server, and a reference index that combines provider facts with clearly labelled approximate matches. | Done; checkpoint accepted 2026-12-19 |
| P4-007 | Logical project model and workspace graph | P0 | Represent projects, their groups, targets, source sets and relationships as a logical model separate from the folder tree, shared by every consumer. | Done |
| P4-008 | Project model providers: Cargo and .NET | P0 | Fill the logical project model for Rust and .NET with real workspace structure, including trusted evaluated models where static reading cannot be correct. | Done |
| P4-009 | Project model providers: Java, JavaScript and TypeScript, Python, C and C++ | P0 | Fill the logical project model for the remaining four ecosystems with the same static-first, evaluated-with-consent approach. | Done |
| P4-010 | Workspace lifecycle: session restore, metadata reload and service unloading **(checkpoint)** | P1 | Restore a workspace to where the user left it, refresh only what an external change affects, and release language services that are no longer needed. | Done (P4-010; ADRs 0103 and 0104 accepted) |
| P4-011 | Solution-wide semantic navigation | P0 | Make declaration, definition, implementation, type definition, usages and symbol search work across projects and roots, with exact and approximate results clearly separated. | Done |
| P4-012 | Hierarchies and related-symbol navigation | P1 | Add type, call and inheritance hierarchies, source-to-test navigation, and navigation into dependencies, generated and decompiled sources. | Done |
| P4-013 | Refactoring transaction engine and safety | P0 | Provide the shared machinery every refactoring uses: preview, conflict and revision validation, approval, coordinated multi-document application, workspace-wide undo and rollback. | Done |
| P4-014 | Refactoring operations by provider capability | P0 | Deliver the refactoring catalogue through providers, each operation offered only where a provider can perform it semantically. | Done |
| P4-015 | Cross-language relationships **(checkpoint)** | P1 | Discover and navigate relationships that cross language boundaries, and automate changes only where the relationship is established reliably. | Done |
| P4-016 | Inspection framework, profiles and workspace-wide analysis | P1 | Give inspections one framework: profiles, severities, project overrides, suppressions, explanations, previewed and batch fixes, and incremental workspace-wide runs. | Done |
| P4-017 | Dead code, unused declarations and unused dependency analysis | P1 | Report unused declarations, unreachable code and unused dependencies using authoritative tooling, with an honest account of what cannot be known. | Done |
| P4-018 | Advanced search and coordinated replace | P1 | Complete workspace search: scopes, dependency search, previews, history and previewed multi-file replace. | Done |
| P4-019 | Structural and semantic search and replace | P1 | Let users search by code structure and by meaning where a provider supports it. | Done |
| P4-020 | Framework intelligence contract and .NET frameworks | P1 | Define how framework-aware intelligence plugs in, and deliver it for representative .NET frameworks. | Done |
| P4-021 | Framework intelligence: Java and JavaScript or TypeScript | P1 | Deliver framework modules for Spring and JPA, and for React, Angular, Vue and Node. | Done |
| P4-022 | Framework and build intelligence: Python, Rust, C and C++ **(checkpoint)** | P1 | Deliver framework modules for Django, Flask and FastAPI, and build-aware intelligence for Rust and C or C++. | Done |
| P4-023 | Advanced editor capabilities | P1 | Complete the functional editor: structural selection, templates and postfix completion, advanced folding and comparison, large documents and international text, on the authoritative Rust document model. | Done |
| P4-024 | Testing maturity: persistent discovery, history and impacted tests | P1 | Make test discovery persistent and incremental, keep evidence-based history, and identify tests likely affected by a change. | Done |
| P4-025 | Profiling maturity | P2 | Extend profiling with memory and allocation views where runtimes support them, comparison, and persistent sessions. | Done |
| P4-026 | Debugging maturity | P1 | Complete advanced debugging: tracepoints, multi-process and remote attach, visualisers, and debugging through generated and decompiled sources. | Done |
| P4-027 | Predictive debugging extensions **(checkpoint)** | P1 | Extend prediction with exception and nullability forecasts, state and lifecycle warnings, explanations and breakpoint suggestions, keeping observed, static and speculative results distinct. | Done |
| P4-028 | Database foundation: connections, credentials and safeguards | P1 (gated) | Introduce a modular database capability with secure connection profiles and safety controls for representative engines. | Gated |
| P4-029 | Database schema intelligence and SQL tooling | P1 (gated) | Provide lazy schema discovery and dialect- and schema-aware SQL editing and execution with bounded results. | Gated |
| P4-030 | Change-impact, API and dependency-upgrade analysis | P1 | Show what a change is likely to affect before committing or refactoring: dependent code, public API and contract changes, affected tests, and the effect of a dependency upgrade. | Done (experimental) |
| P4-031 | Architecture and dependency visualisation with boundary rules | P2 | Visualise project, package and module dependencies and let a team declare and check architectural boundaries. | Done |
| P4-032 | Code evolution and historical context | P2 | Bring history to the point of use: who changed a symbol and why, how often it changes, and what tends to change with it. | Done |
| P4-033 | Repository-aware AI: semantic context and native tools | P1 | Let AI features draw precise, bounded, permission-checked context from Sorite's indexes and act only through Sorite's own capabilities. | Done |
| P4-034 | AI workflows grounded in deterministic evidence **(checkpoint)** | P1 | Deliver the repository-aware workflows, with every claim tied to evidence Sorite computed or marked as hypothesis. | Done |
| P4-034A | External-agent MCP dogfooding pilot | P1 | Optional development adapter over existing AI agent seam; real Claude workflow or documented same-dispatch fallback, safe isolated native instance and evidence. | Done |
| P4-035 | Extension API maturity | P1 | Stabilise declarative extensions: versioned manifests and APIs, dependencies, lifecycle, and the full set of contribution points. | Done, except what waits for the runtime |
| P4-035A | Agent, skill and capability management | P1 | Scoped definitions, skills and instructions; actual capability and MCP connection projections over existing registries; no new execution authority. | Done |
| P4-036 | Executable extension runtime: evaluation and isolated prototype | P2 | Evaluate execution and isolation models for code-running extensions and prototype the preferred one behind a flag, for an owner decision. | Done: a prototype; the runtime itself is EM-016A on |
| P4-037 | Toolchain and environment maturity | P1 | Complete the development-environment experience on top of the Phase 3 toolchain service: health checks, environment configuration, build-system discovery and all six ecosystems. | Done |
| P4-037A | Launched application monitor and profiler integration | P1 | Run-specific CPU/memory history, process identity and redacted launch environment; attach supported optional profilers to owned live runs through shared lifecycle and sampler. | Done |
| P4-038 | Containers: development containers and container execution targets (re-scoped 2026-12-11; Docker and Compose management moved to the [Docker services queue](./docker-services.md))  **Partly done; the rest needs the Docker packages from DS-009 on** ([ledger](./phase-4-validation.md#p4-038)) | P2 | Support container-based workflows through a modular provider: run and inspect containers, recognise development container definitions, and run multi-service applications. | Partial |
| P4-039 | Remote, SSH and WSL development: contract and assessment. **[ADR 0117](../adr/0117-remote-development.md) accepted on 2026-12-26; the experiment in WSL is [P4-039A](./phase-4-validation.md#p4-039a)** | P2 | Decide how Sorite should support remote toolchains and define the provider contract, with a WSL or SSH vertical slice only if the owner approves the architecture. | Done; the slice is an experiment outside product builds |
| P4-040 | Reliability, recovery and failure isolation | P0 | Make Sorite dependable over long sessions: recover from crashes and failed services, migrate state safely, and stay consistent across windows. | Done |
| P4-041 | Security and privacy review of Phase 4 | P0 | Review every capability added in Phase 4 against the security boundaries and fix what the review confirms. | Done |
| P4-042 | Cross-platform validation and compatibility matrix verification | P0 | Validate Phase 4 functionality on Windows x64, macOS Apple Silicon, macOS Intel where available and Linux x64, and bring the compatibility matrices to a verified state. | Done |
| P4-043 | Independent Phase 4 acceptance **(checkpoint)** | P0 | Independently trace every Phase 4 requirement to evidence and report what is complete, partial or deferred, then stop for owner review before Phase 4H. | Presented on 2026-12-26 ([report](./phase-4-validation.md#p4-043), [decision](./phase-4-validation.md#p4-043-owner)) |

## Exclusions and approval gates

Phase 4 does not authorise a frontend migration, a replacement rendering architecture, rewriting mature language servers, unrestricted executable extensions, unapproved tool installation, paid infrastructure, signing credentials, public releases, a marketplace, or major architectural change without approval. Database tooling (P4-028, P4-029), the executable extension runtime beyond a prototype (P4-036) and remote development beyond a contract (P4-039) each need an explicit owner decision.

## Completion

Phase 4 is complete when every approved requirement is implemented, independently reviewed and verified, or deferred with the owner's approval (P4-043), and its features have [phase-end product documentation](../development/product-documentation.md). Work then stops for owner review before Phase 4H.

## Docker services (owner approval 2026-12-11)

The owner approved the [Docker services plan](./docker-services.md) with Phase 4 placement: a reusable Services foundation (ADRs 0067 and 0068) that database tooling (P4-028, P4-029) also builds on, and the `sorite.docker` extension hosted as an interim compiled-in provider (ADR 0069). Its packages DS-001 to DS-023 are taken at the points marked in the Phase 4 queue. They are optional and never block the critical path. P4-038 is re-scoped to development containers and container execution targets.

## Amendment 2026-12-23: contextual extension profiles and recommendations

P4-035 additionally delivers composable extension profiles, declarative catalogue, project/dependency recommendations, shared Extensions UI, explicit profile application and generated language docs. Reuse P4-002/004/007–010/020–022 facts and EM-007/012/016 lifecycle/scopes; completed packages are not reopened. See [canonical requirements](../architecture/platform/extension-management.md#amendment-2026-12-23-contextual-extension-profiles-and-recommendations). P4-041 reviews security and P4-043 verifies the trace; Phase 4H measures it and Phase 4E supplies catalogue entries.

## Amendment 2026-12-23: adaptive hybrid intelligence

[Adaptive hybrid intelligence](../architecture/adaptive-hybrid-intelligence.md) is owner-authorised for P4-023/030/033–035/037/040–043. Reuse existing facts, indexes and lifecycle; no reopening completed packages. Phase 4H owns tuning; Phase 5 exposes validated settings.

## Amendment 2026-12-23: verified hybrid intelligence

[Verified hybrid intelligence](../architecture/adaptive-hybrid-intelligence.md#verified-hybrid-intelligence-differential-verification-and-capability-promotion) extends ADRs 0099/0108 and the adaptive hybrid plan with capability-specific differential tests, independent oracles and evidence-based native preference. Stage 2 bounded C# slice; P4-035/037 metadata, P4-040–043 integrated correctness/security/cross-platform/acceptance. No new package or reopened work; existing stage gates remain.

## Amendment 2026-12-23: analyser feature ownership and selectable runtimes

[Shared analyser feature ownership and runtime selection](../architecture/adaptive-hybrid-intelligence.md#analyser-feature-ownership-and-selectable-runtimes) extends P4-035/037 and P4-040–043: version-aware controls, user overrides, verified native substitution and consistent selected runtime context (fix Python evaluation mismatch). P4H owns measured suppression/default review; P5 settings polish. No new package or reopened work.

## Amendment 2026-12-23: discovery-first optional tools and language-version fallback

[Discovery-first optional tooling](../architecture/toolchains.md#amendment-2026-12-23-discovery-first-optional-tools-and-language-version-fallback) and language-version fallback extend P4-035/037; P4-037A adds the [application monitor](../architecture/resource-monitor.md#amendment-2026-12-23-launched-application-monitoring-and-profiler-integration). Preserve existing completed packages and checkpoint order.

## Amendment 2026-12-24: external-agent MCP dogfooding pilot

[External-agent dogfooding](../architecture/platform/external-agent-dogfooding.md) is a bounded early development pilot, scheduled at the next safe package boundary. Reuse canonical AI capabilities, agent sessions and access rules; P4-035 reconciles contracts, AW-013 measures overhead, P4-040–043 verify. Do not reopen completed work or change production adapter/runtime gates.

## Amendment 2026-12-25: EM-016 follow-up

Stage C is accepted as recorded in [the ledger](./extension-management-validation.md#em-016-owner). P4-034B owns revision-safe document analysis leases, bounded debugger-stop waiting and same-disposable-trial-root synchronisation for the existing external-agent pilot. P4-040 through 043 track unresolved EM-016 reliability findings, repeated applicable cross-platform verification and timing-sensitive tests; do not dismiss unexplained failures as flaky. Matched performance regressions and memory attribution are carried to [Phase 4H](./phase-4h.md#amendment-2026-12-25-em-016-follow-up); the [agent benchmark](./agent-effectiveness-benchmark.md) retains separate model-run approval. No new package or reopened delivered work. Stage D and other runtime/remote/database gates stay unchanged.

## Amendment 2026-12-25: agent, skill and capability management

The owner requests [agent, skill and capability management](../architecture/platform/agent-skill-capability-management.md) as P4-035A, after P4-035 and before P4-036/AW-013. Reuse native AI workbench, capability/agent/extension registries and policy. Add project/user discovery, reviewed context selection, capability and connection inspection; keep runtime, inbound/production MCP and external model gates unchanged. AW-013/014 measure/review; P4-040–043 verify. ADR 0115 is proposed.
