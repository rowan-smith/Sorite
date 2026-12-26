# Phase 4 — Deep language intelligence, indexing and differentiation: execution queue

Requested by the owner on 2026-12-09. **Authorised on 2026-12-18** after Phase 3 was accepted (revision `29b47db9`) and squash-merged into `main` (`b2cf944c`); see the amendment of that date below. Packages 028 and 029 (database tooling) need separate owner approval; without it they move to the backlog and the queue continues at 030.

Canonical requirements: /docs/docs/roadmap/phase-4.md. Evidence ledger: /docs/docs/roadmap/phase-4-validation.md. Programme order and checkpoint protocol: /next-impl/README.md. This directory is a temporary operational queue; permanent documentation lives under /docs/docs/.

## Worker protocol

1. Read AGENTS.md, /.skills/README.md, this README and **only the lowest remaining numbered file** in this directory, then the matching part of the canonical requirements and the skills the file names.
2. Check the file's dependencies against the ledgers and the code. The repository is the source of truth: reuse what exists, do not repeat delivered work, and do not assume planned work was delivered.
3. Implement the smallest cohesive slice that meets every requirement in the file, with error paths, tests and canonical documentation. Record significant decisions as proposed ADRs using the next free ADR number at the time of writing.
4. Run the checks below and record exact commands and real outcomes in the ledger. Never invent a result. Never weaken a test or a security control to pass.
5. Commit as `phase4(NNN): …` and delete the completed file and its line below in the same commit. A blocked package keeps its file with a blocker note; stop work that depends on it and tell the owner.
6. Stop at every checkpoint marked below and wait for the owner. No merge to main, force push, tag, release, signing or publication.

## Docker services queue (owner approval 2026-12-11)

The owner approved the Docker services plan (/docs/docs/roadmap/docker-services.md, ADRs 0067 to 0069) with Phase 4 placement. Its packages live in `../docker-services/` (DS-001 to DS-023) and are taken at the points marked "DS" in the order below, lowest remaining DS file first. The Docker work is optional (P2) and **never blocks the critical path**: while a DS checkpoint waits, packages that do not depend on it continue; a DS package whose prerequisite decision is open is deferred with a blocker note; DS packages unfinished when the queue reaches 040 move behind 043 with the owner's agreement. Commits for those packages use `ds(NNN): …`.

## Extension management queue (owner approval 2026-12-11)

The owner approved the extension management plan (/docs/docs/roadmap/extension-management.md, ADRs 0070 to 0072). Stage A runs in Phase 3 (between 025 and 026). Stages B and C (`../extension-management/` EM-007 to EM-016) run here before P4-035, at the point marked "EM", lowest remaining EM file first, with owner stops at EM-013 and EM-016. Stage D (EM-017, EM-018) follows the runtime direction the owner chose on 2026-12-26 (ADR 0116): EM-016A plans it, and EM-017 waits for the approval of its exceptions. Commits use `em(NNN): …`.

## Checks

- Rust: `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked` for affected crates (flags as CI uses them).
- WebView workbench, when touched: in `apps/desktop-web` run `npm ci`, `npm run check`, `npm test`, `npm run build`, then the locked cargo clippy and tests in `src-tauri` and `session-host`.
- Classify new test targets in `tools/ci/test-tiers.toml`; follow /docs/docs/testing/ci-strategy.md for which tier runs when. Real tools and other operating systems run in the extended tier at checkpoints.
- Docs: `cd docs && npm ci && npm run build`. Never commit generated output.
- Performance numbers are advisory and are never a CI, merge or release gate. Deterministic resource-safety checks may gate.

## Invariants

The Phase 3 invariants in /docs/docs/roadmap/phase-3.md still hold: authoritative Rust core, one owner thread per session, typed bounded bridge, native confirmations outside the WebView, sandbox and CSP intact, lazy activation, bounded queues and caches, workspace trust enforced in the host, frontend roles per ADR 0098 (the native workbench is the default desktop IDE and receives the views; the WebView frontend is the browser and cloud foundation, kept buildable and tested against every shared-core and contract change). Language servers and compiler-backed providers stay authoritative for semantics; every result that is not authoritative is labelled.

## Order

- AG Stages A and B: `../agentic/` AG-001 to AG-012 (agent sessions, ownership, access integration, cleanup; then controlled agentic debugging); checkpoints at AG-006 (architecture and access-policy decision) and AG-012 (agentic debugging accepted for normal sessions). While a checkpoint waits, P4-002 to P4-025 may continue; P4-026, P4-027, P4-033 and P4-034 wait for AG-012 unless the owner decides otherwise
- AW Stages A and B: `../agentic-workbench/` AW-001 to AW-003 (generic workbench mechanisms: tab types, subject contexts, badges, step progress) alongside AG Stage A; AW-004 to AW-009 (Sorite AI contributions, conversation store, bounded run set, Sessions window, conversation tab, Agents window) after AG-006 is accepted; AW-010 checkpoint before P4-033. P4-010 restores contributed tabs and needs AW-002. While AW-010 waits, P4-002 to P4-032 may continue
- **Checkpoint after 006 (006 done): stop for owner review.** Indexing foundation (001–006): storage choice, coordinator behaviour under load, correctness of invalidation and measured cost on the corpus. Evidence: /docs/docs/roadmap/phase-4-validation.md#p4-006-checkpoint.
- **Checkpoint after 010 (010 done): stop for owner review.** Project model and lifecycle (007–010): evaluated-model security, cross-platform project discovery and updated compatibility matrices. Evidence: /docs/docs/roadmap/phase-4-validation.md#p4-010-checkpoint.
- **Checkpoint after 015 (015 done): stop for owner review.** Navigation and refactoring (011–015): data-safety of workspace transactions, provider coverage and honest capability reporting. Evidence: /docs/docs/roadmap/phase-4-validation.md#p4-015-checkpoint.
- **Checkpoint after 022 (022 done): stop for owner review.** Inspections, search and framework intelligence (016–022): compatibility matrices fully refreshed and capability claims audited against evidence. Evidence: /docs/docs/roadmap/phase-4-validation.md#p4-022-checkpoint.
- **Checkpoint after 027 (done): stop for owner review.** Editor, testing, profiling and debugging maturity (023–027): regression review against Phase 3 behaviour and updated measurements.
- DS Stage A (only if the owner has approved database tooling): `../docker-services/` DS-001 to DS-006, Services foundations that P4-028 builds on; checkpoint at DS-006
- 028: Database foundation: connections, credentials and safeguards (`028-database-connections.md`; depends: Owner approval; Phase 3 013C (secure storage and consent patterns); P4-001)
- 029: Database schema intelligence and SQL tooling (`029-database-schema-sql-tooling.md`; depends: P4-028)
- **Checkpoint after 034 (034 done, accepted 2026-12-23; 028 and 029 gated): stop for owner review.** Database (if approved), differentiation features and AI (028–034): security review of new data flows and owner confirmation of which experimental features stay enabled. Evidence: /docs/docs/roadmap/phase-4-validation.md#p4-034-checkpoint.
- AG Stage C (part): `../agentic/` AG-013, AG-014, AG-015, AG-017 (testing and coverage, profiling and listings, language intelligence and VCS and package proposals, HTTP client)
- AW-011 and AW-012: `../agentic-workbench/` (engineering integration and provenance; concurrency, conflicts and worktree evaluation with a decision request)
- 034A: External-agent MCP dogfooding pilot. Done and accepted by the owner 2026-12-24 with ADR 0112 (ledger #p4-034a-owner).
- 034B: Open files for analysis without a tab, waiting calls, development-session limits, and one trial folder for the agent and Sorite: done 2026-12-25 (ledger #p4-034b)
- EM Stages B and C: `../extension-management/` EM-007 to EM-016 (first-party modularity, disable contract, scopes, diagnostics); checkpoints at EM-013 and EM-016
- 035: Extension API maturity: done 2026-12-25 (ledger #p4-035).
- 035A: Agent, skill and capability management: done 2026-12-25 (ledger #p4-035a).
- 035B: Framework templates and further inspectors (`035B-framework-language-intelligence.md`; **proposed, not placed**: carried from P4-035, skipped until the owner places it).
- DS Stage A (if it did not run before 028): `../docker-services/` DS-001 to DS-006; checkpoint at DS-006
- DS Stages B and C: `../docker-services/` DS-007 to DS-016; checkpoints at DS-010 and DS-016
- AG-016: Docker Services orchestration (`../agentic/`; after DS-016; deferred with a blocker note otherwise)
- 037: Toolchain and environment maturity: done 2026-12-25 (ledger #p4-037).
- 037A: Launched application monitor and profiler integration: done 2026-12-25 (ledger #p4-037a).
- 038: Containers, development containers and multi-service execution (`038-containers-multi-service.md`; depends: Phase 3 018; P4-037). **Recognition and assessments done 2026-12-25; build and start blocked by DS-007**
- 036A: Extension ecosystem interoperability, assessment only (`036A-extension-ecosystem-interoperability.md`; owner request 2026-12-26; after DS-007, in a gap where a checkpoint is open)
- EM-016A: `../extension-management/`, plan of the extension runtime and its exceptions (after DS-010, while its checkpoint is open)
- 039: Remote, SSH and WSL development: done, ADR 0117 accepted 2026-12-26 (ledger #p4-039).
- 039A: Experimental workspace host in WSL (`039A-wsl-workspace-host-prototype.md`; after DS-010, while a checkpoint is open; moves behind P4-043 if unfinished when P4-040 can start)
- DS Stages D and E: `../docker-services/` DS-017 to DS-022; checkpoint at DS-022 (DS-023 waits for a runtime decision)
- AG-018 (only if database tooling is approved and P4-029 is complete; otherwise deferred explicitly), then AG-019 final agentic checkpoint. Gated or optional AG packages unfinished here move behind P4-043 with the owner's agreement and never block P4-040 to P4-043
- AG-020 and AW-015: designs accepted 2026-12-26, built after P4-040 and before P4-041, so that its review covers them (`../agentic/`, `../agentic-workbench/`; each stops before activation)
- AW-013 (performance and resource validation; needs EM-011's `sorite.ai` packaging) and AW-014 final agentic workbench checkpoint, before P4-040
- 040: Reliability, recovery and failure isolation (`040-reliability-recovery.md`; depends: P4-001 to P4-037 as delivered)
- 041: Security and privacy review of Phase 4 (`041-security-privacy-review.md`; depends: P4-040)
- 042: Cross-platform validation and compatibility matrix verification (`042-cross-platform-validation.md`; depends: P4-041)
- 043: Independent Phase 4 acceptance (`043-final-acceptance.md`; depends: All Phase 4 packages complete or explicitly deferred by the owner)
  - **Checkpoint: stop for owner review.** End of Phase 4. Phase 4H does not start without the owner's approval.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md). Every Phase 4 package with a user-interface part carries a section of this name that says where the view lives in the unified shell. Views are built natively on the shared shell, tokens and components and follow the rules for every package in unified-ui.md. P4-003 and P4-004 make "Invalidate caches", Power Save Mode and the indexing status real; P4-007 to P4-009 supply the focused project view; P4-028 and P4-029 (still gated) supply the Database tool window.

## Amendment 2026-12-12: agentic operation (ADRs 0076, 0077)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-operation.md, queue /next-impl/agentic/). Agentic operation packages live in `../agentic/` (AG-001 to AG-019) and are taken at the points marked "AG" in the order above, lowest remaining AG file first, by the Phase 4 queue owner; commits `agentic(AG-NNN): …`. Stages A and B start after P4-001 and before P4-026, P4-027, P4-033 and P4-034. The AI debugger-control exclusion stays in force until AG-006, and agentic debugging is not available in normal sessions until AG-012. Optional or gated AG packages (AG-016, AG-018) never block approved work. AG-002's session-addressed debugger refactor may already have landed in Phase 3 with the Phase 3 queue owner's agreement; AG-001 checks.

## Amendment 2026-12-12: unified agentic workbench (ADRs 0080, 0081, 0082)

Approved by the owner on 2026-12-12 (/docs/docs/roadmap/agentic-workbench.md#owner-decision-2026-12-12). Agentic workbench packages live in `../agentic-workbench/` (AW-001 to AW-014) and are taken at the points marked "AW" in the order above by the Phase 4 queue owner, with views coordinated with the native frontend queue owner; commits `workbench(AW-NNN): …`. Stops at AW-010, AW-012's decision request and AW-014. Amended packages: P4-010, P4-033, P4-034, P4-035, P4-040, P4-041; AG-003, AG-005, AG-010; EM-011. Nothing changes in Phase 3, 036 or NF-020.

## Amendment 2026-12-17: verification policy and frontend roles (ADR 0098)

Standing owner decisions ([ADR 0098](/docs/docs/adr/0098-verification-policy-and-frontend-roles.md)). No package in this queue stays open solely because owner-run, manual hardware or physical-machine evidence is unavailable. Such checks (hardware performance, manual accessibility and screen readers, input methods, GPU, scaling, HiDPI and multi-monitor, physical install and launch, manual OS integration, owner-run kit items) are deferred, not waived, to the final Phase 5 production qualification checkpoint (FINAL-000, `next-impl/phase-5-final/000-deferred-owner-hardware-verification.md`); a package lists any such item there and closes on its automated evidence. Automated correctness, security, integration and applicable CI verification remain mandatory and are not weakened. The native frontend is the default desktop IDE; the WebView frontend is the foundation for the future browser and cloud IDE. No public release is authorised.

## Amendment 2026-12-18: owner authorisation and standing requirements

Rowan authorised Phase 4 on 2026-12-18, in the thread "Implement Sorite Phase 4". The brief adds standing requirements that apply to **every** package in this queue and in the DS, EM, AG and AW queues it hosts. Packages whose text predates them are read with them.

**Integration.** Work starts from `main` at the Phase 3 squash merge `b2cf944c`, on a dedicated Phase 4 branch. The Phase 3 development history, acceptance evidence and commit references are preserved (the pull request's head `ec123255` keeps the full history; nothing is rewritten).

**Frontends.** The native workbench is the default desktop IDE and receives every new view. The WebView frontend is the foundation for the browser and cloud IDE: it is kept buildable and tested against every shared-core and contract change, and gains views only where a package says so. The shared Rust core is authoritative. No frontend or rendering framework migration. Where a package names `apps/desktop-web`, React or CodeMirror as the home of a view, read the native workbench.

**Instant interaction and progressive intelligence.**
- The workbench and the active document become interactive as early as possible. Editing never waits on workspace discovery, indexing, session restoration or language-server start.
- Inactive documents and optional services are restored progressively. Indexes persist across sessions and valid cached information is reused.
- Work is prioritised: the active document, then its project, then relevant dependencies. Invalidation and updates are incremental.
- Intelligence states are explicit: ready, partial, stale and unavailable. Refactorings and semantic results that would be unsafe or misleading on incomplete information are refused or labelled.
- Queues, caches and concurrency are bounded, with cancellation and backpressure. Background processing cannot starve interactive work.
- The conditional branded splash stays for genuinely slow starts, with no artificial minimum duration.

**Performance and resource efficiency.** A reproducible Phase 3 baseline is recorded before substantial Phase 4 implementation (P4-001): cold and warm startup, time to first frame, time to editable document, time to semantic readiness, process-tree memory, idle and active CPU, typing and interaction latency, large and polyglot workspaces, language-service resource use, memory reclamation and long-session stability. Relevant changes are measured against it throughout Phase 4. Storage, data structures, scheduling and cache policies are chosen on evidence. Correctness, security and functionality are never traded for a number, and no number is a CI gate.

**Intelligence correctness.** Explicit contracts for semantic authority, provenance, confidence and freshness (P4-002). Compiler-backed facts, provider-derived information, syntactic approximations, textual matches and AI hypotheses stay distinguishable. Predictive debugging, change-impact analysis, architecture intelligence, refactoring, inspections and agentic AI consume the shared intelligence infrastructure where appropriate. Speculative results are never presented as verified.

**Verification.** Vertical slices, canonical architecture docs and ADRs, exact commands and real results, cross-platform matrices, regression tests for confirmed defects, product documentation with real screenshots, workspace trust and extension isolation, the Rono commit identity and Sorite names. Physical-hardware and owner-run checks stay deferred to FINAL-000 (ADR 0098), not waived.

**Boundaries.** Stop at the first mandatory checkpoint or earlier owner decision. Database tooling, executable extension runtimes, remote development and other gated decisions keep their approval requirements. No major architectural change, scope expansion, distribution, signing, release or merge into `main` without the owner.

## Amendment 2026-12-23: contextual extension profiles and recommendations

P4-035 owns contextual recommendation profiles after EM-016; EM-007/012 supply lifecycle and scopes; P4-041 and P4-043 include security and acceptance. Reuse delivered project/index/framework facts without reopening completed packages. Canonical specification: /docs/docs/architecture/platform/extension-management.md (2026-12-23 amendment). P4H-004/009/010 and P4E-001/900 carry downstream obligations. No phase or checkpoint order changes.

## Amendment 2026-12-23: adaptive hybrid intelligence

Standing owner-authorised requirements: /docs/docs/architecture/adaptive-hybrid-intelligence.md. Each worker reads the delivery trace and applies its relevant acceptance criteria: 023 fast paths/progressive completion; 030/033/034 index-first evidence; 035/037 provider capabilities and versioned configuration; 040/041/042/043 lifecycle, trust, parity and final trace. If 023 is closed carry to P4H-004/009; do not reopen accepted packages.

## Amendment 2026-12-23: verified hybrid intelligence

Read /docs/docs/architecture/adaptive-hybrid-intelligence.md and ADRs 0099/0108. Stage 2 supplies initial C# differential tests and LINQ oracle; P4-035/037 reuse capability/version/context metadata; P4-040–043 enforce deterministic regressions, authority/privacy, cross-platform evidence and independent acceptance trace. No product shadow queries, duplicate semantic engines, confidence elevation from agreement or default C# provider change. Existing gates and completed packages preserved.

## Amendment 2026-12-23: launched application monitoring and profiler integration

Owner-requested P4-037A follows 037 before 038; reuse the existing resource sampler, run/debug ownership and profiling plans. Do not reopen P4-025/026 or change existing checkpoints/gated scopes. See /docs/docs/architecture/resource-monitor.md and profiling.md; discovery-first optional tools and language-version fallback belong to 035/037 and Phase 4H.

## Amendment 2026-12-24: external-agent MCP dogfooding pilot

Owner-requested P4-034A uses the existing external-agent seam and shared agent tool registry. Follow /docs/docs/architecture/platform/external-agent-dogfooding.md, proposed ADR 0112 and AGENTS.md. Prove actual Claude use or document concrete environment blocker with same-dispatch CLI fallback. No production adapter/extension runtime or new authority approved.

## Amendment 2026-12-24: P4-034A accepted; P4-034B

The owner accepted P4-034A and ADR 0112 as a bounded development-only pilot (ledger phase-4-validation.md#p4-034a-owner). P4-034B delivers the approved shared open-for-analysis capability and evaluates configurable, bounded development-session operation limits. Production MCP exposure and expanded execution authority remain separately gated.

## Amendment 2026-12-25: agent, skill and capability management

Owner-requested [management specification](/docs/docs/architecture/platform/agent-skill-capability-management.md) and proposed ADR 0115 add P4-035A after 035, before 036 and AW-013. Existing checkpoints and runtime/production adapter gates remain. AW-013/014 and P4-040–043 cover the delivered slice; no reopening completed packages.
