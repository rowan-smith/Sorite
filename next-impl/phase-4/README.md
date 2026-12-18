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

The owner approved the extension management plan (/docs/docs/roadmap/extension-management.md, ADRs 0070 to 0072). Stage A runs in Phase 3 (between 025 and 026). Stages B and C (`../extension-management/` EM-007 to EM-016) run here before P4-035, at the point marked "EM", lowest remaining EM file first, with owner stops at EM-013 and EM-016. Stage D (EM-017, EM-018) waits for an explicit runtime decision after P4-036. Commits use `em(NNN): …`.

## Checks

- Rust: `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked` for affected crates (flags as CI uses them).
- WebView workbench, when touched: in `apps/desktop-web` run `npm ci`, `npm run check`, `npm test`, `npm run build`, then the locked cargo clippy and tests in `src-tauri` and `session-host`.
- Classify new test targets in `tools/ci/test-tiers.toml`; follow /docs/docs/testing/ci-strategy.md for which tier runs when. Real tools and other operating systems run in the extended tier at checkpoints.
- Docs: `cd docs && npm ci && npm run build`. Never commit generated output.
- Performance numbers are advisory and are never a CI, merge or release gate. Deterministic resource-safety checks may gate.

## Invariants

The Phase 3 invariants in /docs/docs/roadmap/phase-3.md still hold: authoritative Rust core, one owner thread per session, typed bounded bridge, native confirmations outside the WebView, sandbox and CSP intact, lazy activation, bounded queues and caches, workspace trust enforced in the host, frontend roles per ADR 0098 (the native workbench is the default desktop IDE and receives the views; the WebView frontend is the browser and cloud foundation, kept buildable and tested against every shared-core and contract change). Language servers and compiler-backed providers stay authoritative for semantics; every result that is not authoritative is labelled.

## Order

- 001: Phase 3 reconciliation, architecture review and dogfooding corpus (`001-phase3-reconciliation-dogfood-corpus.md`; depends: Phase 3 package 039 accepted by the owner)
- AG Stages A and B: `../agentic/` AG-001 to AG-012 (agent sessions, ownership, access integration, cleanup; then controlled agentic debugging); checkpoints at AG-006 (architecture and access-policy decision) and AG-012 (agentic debugging accepted for normal sessions). While a checkpoint waits, P4-002 to P4-025 may continue; P4-026, P4-027, P4-033 and P4-034 wait for AG-012 unless the owner decides otherwise
- AW Stages A and B: `../agentic-workbench/` AW-001 to AW-003 (generic workbench mechanisms: tab types, subject contexts, badges, step progress) alongside AG Stage A; AW-004 to AW-009 (Sorite AI contributions, conversation store, bounded run set, Sessions window, conversation tab, Agents window) after AG-006 is accepted; AW-010 checkpoint before P4-033. P4-010 restores contributed tabs and needs AW-002. While AW-010 waits, P4-002 to P4-032 may continue
- 002: Semantic fact model: authoritative and approximate knowledge (`002-semantic-fact-model.md`; depends: P4-001)
- 003: Persistent index store, schema versioning and corruption recovery (`003-persistent-index-store.md`; depends: P4-002)
- 004: Indexing coordinator: scheduling, invalidation, recovery and status (`004-indexing-coordinator.md`; depends: P4-003)
- 005: File, path and text search indexes (`005-file-path-text-indexes.md`; depends: P4-004)
- 006: Symbol, declaration and reference indexes (`006-symbol-reference-indexes.md`; depends: P4-002, P4-004)
  - **Checkpoint: stop for owner review.** Indexing foundation (001–006): storage choice, coordinator behaviour under load, correctness of invalidation and measured cost on the corpus.
- 007: Logical project model and workspace graph (`007-logical-project-model.md`; depends: P4-002, P4-004. Uses Phase 3 028 dependency graph)
- 008: Project model providers: Cargo and .NET (`008-project-models-rust-dotnet.md`; depends: P4-007; Phase 3 013A–013E, 017)
- 009: Project model providers: Java, JavaScript and TypeScript, Python, C and C++ (`009-project-models-jvm-js-python-cpp.md`; depends: P4-007; Phase 3 014, 015, 016, 017)
- 010: Workspace lifecycle: session restore, metadata reload and service unloading (`010-workspace-lifecycle.md`; depends: P4-007, P4-008, P4-009)
  - **Checkpoint: stop for owner review.** Project model and lifecycle (007–010): evaluated-model security, cross-platform project discovery and updated compatibility matrices.
- 011: Solution-wide semantic navigation (`011-solution-wide-navigation.md`; depends: P4-006, P4-007, P4-010)
- 012: Hierarchies and related-symbol navigation (`012-hierarchies-related-navigation.md`; depends: P4-011; Phase 3 021–026)
- 013: Refactoring transaction engine and safety (`013-refactoring-transaction-engine.md`; depends: P4-011)
- 014: Refactoring operations by provider capability (`014-refactoring-operations.md`; depends: P4-013; P4-002 analysis-host contract)
- 015: Cross-language relationships (`015-cross-language-relationships.md`; depends: P4-006, P4-007, P4-011)
  - **Checkpoint: stop for owner review.** Navigation and refactoring (011–015): data-safety of workspace transactions, provider coverage and honest capability reporting.
- 016: Inspection framework, profiles and workspace-wide analysis (`016-inspection-framework.md`; depends: P4-004, P4-007, P4-013)
- 017: Dead code, unused declarations and unused dependency analysis (`017-dead-code-unused-dependencies.md`; depends: P4-016; Phase 3 028)
- 018: Advanced search and coordinated replace (`018-advanced-search-replace.md`; depends: P4-005, P4-007, P4-013)
- 019: Structural and semantic search and replace (`019-structural-semantic-search.md`; depends: P4-018, P4-006)
- 020: Framework intelligence contract and .NET frameworks (`020-framework-intelligence-dotnet.md`; depends: P4-008, P4-011, P4-016)
- 021: Framework intelligence: Java and JavaScript or TypeScript (`021-framework-intelligence-java-js.md`; depends: P4-020, P4-009)
- 022: Framework and build intelligence: Python, Rust, C and C++ (`022-framework-intelligence-python-rust-cpp.md`; depends: P4-020, P4-008, P4-009)
  - **Checkpoint: stop for owner review.** Inspections, search and framework intelligence (016–022): compatibility matrices fully refreshed and capability claims audited against evidence.
- 023: Advanced editor capabilities (`023-advanced-editor-capabilities.md`; depends: P4-001, P4-013; Phase 3 012)
- 024: Testing maturity: persistent discovery, history and impacted tests (`024-testing-maturity.md`; depends: P4-004, P4-007, P4-011; Phase 3 026, 027)
- 025: Profiling maturity (`025-profiling-maturity.md`; depends: Phase 3 031–033; P4-001)
- 026: Debugging maturity (`026-debugging-maturity.md`; depends: Phase 3 019, 021–025; P4-001)
- 027: Predictive debugging extensions (`027-predictive-debugging-extensions.md`; depends: Phase 3 020; P4-016, P4-026)
  - **Checkpoint: stop for owner review.** Editor, testing, profiling and debugging maturity (023–027): regression review against Phase 3 behaviour and updated measurements.
- DS Stage A (only if the owner has approved database tooling): `../docker-services/` DS-001 to DS-006, Services foundations that P4-028 builds on; checkpoint at DS-006
- 028: Database foundation: connections, credentials and safeguards (`028-database-connections.md`; depends: Owner approval; Phase 3 013C (secure storage and consent patterns); P4-001)
- 029: Database schema intelligence and SQL tooling (`029-database-schema-sql-tooling.md`; depends: P4-028)
- 030: Change-impact, API and dependency-upgrade analysis (`030-change-impact-analysis.md`; depends: P4-011, P4-024; Phase 3 007, 028, 029)
- 031: Architecture and dependency visualisation with boundary rules (`031-architecture-visualisation-boundaries.md`; depends: P4-007, P4-016; Phase 3 028)
- 032: Code evolution and historical context (`032-code-evolution-context.md`; depends: Phase 3 009; P4-006)
- 033: Repository-aware AI: semantic context and native tools (`033-repository-aware-ai-context.md`; depends: P4-006, P4-007, P4-011, P4-016, P4-024; Phase 3 036)
- 034: AI workflows grounded in deterministic evidence (`034-ai-workflows-evidence.md`; depends: P4-033, P4-030)
  - **Checkpoint: stop for owner review.** Database (if approved), differentiation features and AI (028–034): security review of new data flows and owner confirmation of which experimental features stay enabled.
- AG Stage C (part): `../agentic/` AG-013, AG-014, AG-015, AG-017 (testing and coverage, profiling and listings, language intelligence and VCS and package proposals, HTTP client)
- AW-011 and AW-012: `../agentic-workbench/` (engineering integration and provenance; concurrency, conflicts and worktree evaluation with a decision request)
- EM Stages B and C: `../extension-management/` EM-007 to EM-016 (first-party modularity, disable contract, scopes, diagnostics); checkpoints at EM-013 and EM-016
- 035: Extension API maturity (`035-extension-api-maturity.md`; depends: P4-001; EM-016)
- DS Stage A (if it did not run before 028): `../docker-services/` DS-001 to DS-006; checkpoint at DS-006
- 036: Executable extension runtime: evaluation and isolated prototype (`036-executable-extension-runtime-evaluation.md`; depends: P4-035)
- DS Stages B and C: `../docker-services/` DS-007 to DS-016; checkpoints at DS-010 and DS-016
- AG-016: Docker Services orchestration (`../agentic/`; after DS-016; deferred with a blocker note otherwise)
- 037: Toolchain and environment maturity (`037-toolchain-maturity.md`; depends: Phase 3 013A–013E; P4-008, P4-009)
- 038: Containers, development containers and multi-service execution (`038-containers-multi-service.md`; depends: Phase 3 018; P4-037)
- 039: Remote, SSH and WSL development: contract and assessment (`039-remote-development-assessment.md`; depends: P4-037, P4-038)
- DS Stages D and E: `../docker-services/` DS-017 to DS-022; checkpoint at DS-022 (DS-023 waits for a runtime decision)
- AG-018 (only if database tooling is approved and P4-029 is complete; otherwise deferred explicitly), then AG-019 final agentic checkpoint. Gated or optional AG packages unfinished here move behind P4-043 with the owner's agreement and never block P4-040 to P4-043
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
