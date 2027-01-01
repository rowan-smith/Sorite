# Phase 2.5 execution queue (temporary; not canonical docs)

Baseline: ce2494c (main, hardened Phase 2). Source: the Phase 2.5 specification (frontend modernisation, Tauri 2 + React + TypeScript + CodeMirror 6), reconciled with the repository in docs/docs/roadmap/phase-2-5-feasibility.md. This is the same temporary operational exception to AGENTS.md as the Phase 2 and hardening queues; permanent documentation goes in docs/docs/.

## Approval gate

001–004K are the feasibility effort (accepted 2026-12-07). 005–013 are approved; **stop after 013**. 014 requires separate approval. If feasibility is rejected, delete 005–014 and this README, keep the egui app, and keep the assessment as the record.

## Worker protocol
1. Read AGENTS.md, .skills/README.md, this file, the lowest remaining numbered file ONLY, ADR 0027 and docs/docs/architecture/desktop-web.md. Inspect current code; names in task files are proposals unless marked existing.
2. Smallest working vertical slice with error paths, regression tests and canonical docs. The egui app (apps/desktop) stays buildable, tested and unchanged in behaviour until 014.
3. Checks: cargo fmt --all -- --check; cargo clippy -D warnings and cargo test --locked for affected crates; for apps/desktop-web: npm ci, npm run check (tsc strict), npm test (Vitest), npm run build, and cargo clippy/test in src-tauri with --locked. Docs: cd docs && npm ci && npm run build.
4. Record evidence in docs/docs/roadmap/phase-2-5-feasibility.md (001–004) or a phase-2-5 migration log (005+): task id, files, decisions, tests, exact commands and real outcomes, measurements with environment, limitations, unverified behaviour, blockers. Never fabricate results; numbers are advisory, never CI gates.
5. Delete the task file in the same commit as its code, tests and evidence ("phase2.5(NNN): ..."). A blocked task keeps its file with a short blocker note. No force-push, no merge, no release.

## Shared invariants
- Rust (ide-core::Ide, ide-text::Document) is authoritative for text, revisions, undo/redo, selection of record, persistence, trust, AI approval and processes. React is presentation; CodeMirror is a revision-tagged replica.
- One undo history (Rust). CodeMirror history extension is never enabled for Rust-backed documents.
- Edits cross the bridge as incremental UTF-16 changes against an explicit base revision; never whole documents per keystroke. Revisions travel as decimal strings.
- One owner thread per Ide session; frontend handlers never hold the session. No global lock across process, network or slow filesystem work.
- Every bridge input is untrusted: validate ids, generations, revisions, ranges, sizes and paths (workspace-relative only). No generic filesystem, shell, process or network command; no Tauri plugin that grants them.
- Trust, sharing and AI approvals are confirmed outside the WebView (native dialog or existing core rule), never by a WebView call alone.
- Bounded queues, payloads and event subscriptions with explicit overload behaviour; stale events rejected by session generation and revision.
- New dependencies need licence, maintenance and size review in docs/docs/development/dependencies.md; lockfiles committed.

## Extended feasibility (004A–004J)

**Status (2026-12-08): 005–013 complete. STOPPED for the final architectural and feature-parity review (results: docs/docs/roadmap/phase-2-5-migration.md, section 013). 014 needs separate explicit approval.**

**Review follow-ups (before 005):** sandbox on by default via the pinned Wry patch with diagnostics and isolation regression tests (also as an unprivileged user); renderer policy applied before WebView creation and better GPU detection; open/close memory cycles with CodeMirror mounted; lazy-load diagnostic/self-test/benchmark modules. Native-platform validation as early as hardware allows; never claimed without it.

Requested by the owner after 004 (Tauri 3, Servo, runtime independence). Same protocol and invariants. Experimental hosts live in their own Cargo workspaces with pinned versions and are never part of mandatory CI; the egui app and the Tauri 2 candidate stay working. Stop a Servo line of work and record the reason if basic CodeMirror editing is incompatible, document correctness or security boundaries cannot be kept, it needs a substantial engine fork, dependencies cannot be resolved, the platform prevents evaluation, or performance cannot be measured reliably. No open-ended Servo repair. **Stop after 004J** for the owner's runtime selection.

## Order
001 architecture review, ADR, benchmark plan; 002 Tauri + React host; 003 CodeMirror bridge; 004 bridge correctness and feasibility assessment; 004A bridge correctness fixes; 004B Tauri 3 + Wry; 004C Servo integrations; 004D Servo candidate; 004E browser compatibility; 004F transport independence; 004G comparative performance; 004H security; 004I licensing and maintenance; 004J assessment and runtime ADR; 004K final feasibility hardening. STOP for architectural review. Then, if approved: 005 production bridge (done); 006 workbench (done); 007 editor features (done); 008 appearance and decorations (done); 009 workspace and languages (done); 010 tasks, terminal, debugging (done); 011 AI and extensions (done); 012 platforms, accessibility, security (done); 013 performance and parity (done); 014 integration and handoff.

## Phase 2.5H — Performance hardening (authorised 2026-12-08)

The owner accepted 005–013 functionally but not their performance, and authorised Phase 2.5H instead of 014. Work H01–H10 in order; commits "phase2.5h(NNN): ...". Evidence log: docs/docs/roadmap/phase-2-5h.md (Task 013 numbers stay unchanged in the migration log for comparison). Each optimisation: measure the bottleneck, record alternatives, smallest maintainable change, regression tests, targeted benchmark, before/after, limitations, commit. Advisory targets: idle PSS under 150 MiB (about 200 interim), warm startup under 300 ms, typing-to-frame p95 under 25 ms (preferably 16.7), near-zero idle CPU, tab switch p95 under 25 ms, no fixed diagnostic delay, bounded inactive-editor memory and reclamation. Never disable the sandbox, CSP, native dialogs or functionality to meet a number; no CodeMirror fork or new framework rewrite without evidence and approval. **Stop after H10**; 014 and Phase 3 need separate approval.

**Status (2026-12-09): H01–H10 complete and reviewed. Owner decisions recorded in ADR 0029 (WebView is the primary development frontend and the production default; egui kept as a lightweight fallback; no duplicate UI work; no other framework migration). The default-selection and docs part of 014 is done; its Phase 3 handoff is not started. 014 and Phase 3 still need separate explicit approval.**

**Status (2026-12-10): 014 is CLOSED AS SUPERSEDED by owner decision.** Its default-selection and documentation part was done under ADR 0029; egui is not retired (it is the initial toolkit of the native workbench, ADR 0044); the Phase 3 hand-over happened through the Phase 3 queue. The file `014-integration-handoff.md` was removed with this note. Nothing else of the Phase 2.5 record changes.

## Phase 3 queue (owner request 2026-12-09)

The owner has requested the Phase 3 requirements and addenda be prepared for sequential implementation. Begin at `phase-3/README.md`, then `phase-3/001-phase2-review.md`. This does not retire egui or reverse ADR 0029. The old 014 remains separately gated and intact; Phase 3 task 001 reconciles technical prerequisites without assuming separate 014 approval. No automatic signing, installers or publication; see ADR 0029 and Phase 3 task 038. Do not mix the queues or delete this Phase 2.5 record when closing Phase 3. (The old 014 was closed as superseded on 2026-12-10; see the status note above.)

## Remaining programme: Phases 3 to 5 (owner request 2026-12-09)

One sequential order covers all remaining work. Finish each queue before the next one starts, and start a queue only with the owner's approval at the checkpoint that ends the previous one. Within a queue, always take the lowest remaining numbered file. The plan and its reasoning are in /docs/docs/roadmap/remaining-roadmap.md.

| Order | Queue | Packages | Starts after |
|---|---|---|---|
| 1 | `phase-3/` (removed) | 001–039 with 013A–013E | **accepted 2026-12-18** (revision `29b47db9`); queue directory removed at final approval |
| 1A | `platform-foundations/` | PF-001 to PF-016 with PF-006A (Phase 3A) | interleaved with Phase 3: see below |
| 2 | `phase-4/` | P4-001 to P4-043 | **authorised 2026-12-18** after Phase 3 was squash-merged into `main` (`b2cf944c`). Start from /docs/docs/roadmap/phase-4-handoff.md; owner brief in `phase-4/README.md` (amendment 2026-12-18) |
| 3 | `phase-4h/` | P4H-001 to P4H-019 | **accepted 2027-01-01**; P4H-018 stays for paid runs that need a separate approval |
| 4 | `phase-4e/` | P4E-001, owner extension packages P4E-002 onward, P4E-900 | **authorised 2027-01-01** with the acceptance of Phase 4H; see "First-party extensions queue" below |
| 5 | `phase-5/` | P5-001 to P5-020 | owner accepts Phase 4E (P4E-900) |
| 6 | `phase-5-final/` | FINAL-001 | owner accepts Phase 5 (P5-020) |

### Platform Foundations queue, Phase 3A (owner approval 2026-12-10)

`platform-foundations/` holds PF-001 to PF-016 and PF-006A. It is executed **by the Phase 3 queue owner**, who owns `ide-core` and the shared crates below it, interleaved with Phase 3. The combined order is:

1. The current Phase 3 package to a safe integration point, then 013B and 013C as queued.
2. **Stage A:** PF-001, PF-002 (both before 013D starts), PF-003 (any time before 013E).
3. 013D, 013E. The 013E checkpoint also reviews Stage A and decides the formal acceptance of ADRs 0055 to 0057.
4. **Stage B:** PF-004, PF-005, PF-006, PF-006A, PF-007, PF-008, PF-009, PF-010. Checkpoint after PF-010.
5. 014, 015, 016, 017.
6. **Stage C:** PF-011 to PF-016. Checkpoint at PF-016; Phase 3 018 does not start before the owner accepts it.
7. 018 onward as queued.

Within each directory the lowest-remaining-file rule still applies; this list says which directory is current. The native frontend queue consumes the results (NF-007 uses PF-004, PF-007 and PF-010; NF-008 uses PF-002 and PF-006A) and defines no shared contract. Plan, traceability and owner requirements: /docs/docs/roadmap/phase-3a.md. No executable extension runtime, remote transport, external AI protocol or SDK licence is selected without the owner's separate approval.

### Native frontend migration queue (owner decision 2026-12-10)

`native-frontend/` holds packages NF-001 to NF-029 for ADR 0044 (native workbench and editor, WebViews on demand). **It is prepared and not started; it is worked only on the owner's instruction.** It runs beside the table above, not inside it:

- Phase 3 continues to 013E, which is the parity freeze for the WebView workbench. After 013E the WebView workbench receives fixes, not new views.
- NF-001 to NF-010 (foundation) may run alongside Phase 3. Phase 3 packages from 018 on build their views natively and only after NF-018 (checkpoint B); their core, contracts and tests may proceed earlier.
- Phase 5 targets the native frontend and does not start before NF-026 (parity).
- Shared crates belong to the Phase 3 queue within the decisions of the foundational architecture review; see the ownership rules in `native-frontend/README.md`.
- NF checkpoints: 010, 018, 026, 027 (default switch, explicit owner approval and mandatory hardware, accessibility and input-method verification) and 029.

### Unified UI integration (owner request 2026-12-11)

The owner asked for the unified interface (/docs/docs/roadmap/unified-ui.md, prototype in /docs/static/design/) to be built as we go, for delivered work to be brought onto it, and for a polish pass at the end.

- `unified-ui/` holds the foundation and retrofit packages UI-001 to UI-008. The native frontend queue's owner works them after the NF package in progress and **before NF-013**. UI-008 is an owner checkpoint; while it waits, only NF-013 may proceed.
- Every remaining package that adds or changes a view (NF-013 on, Phase 3 018 on, Phase 4, Phase 4H 001, 002 and 017) carries a section "Amendment 2026-12-11: unified UI integration" naming its place in the shell. The rules for every package are in unified-ui.md.
- Phase 5 is the polish phase: each P5 package starts from what was delivered earlier and never rebuilds a complete area. Its design reference is unified-ui.md, which replaces the Architect values.
- The interface is built natively only (ADR 0044); the frozen WebView workbench is not restyled.
- Database tooling stays gated (P4-028, P4-029): no Database entry exists before the owner approves and the capability is delivered.

Identifiers are unique across queues: Phase 3 keeps its bare numbers (inserted packages take a letter suffix, as 004A–004K did in Phase 2.5); later queues use the prefixes P4, P4H, P4E, P5 and FINAL; Phase 3A uses PF. The Phase 2.5 file `014-integration-handoff.md` was closed as superseded on 2026-12-10. The native frontend queue uses the prefix NF. The unified UI queue uses the prefix UI.

### Docker services queue (owner approval 2026-12-11)

`docker-services/` holds DS-001 to DS-023 for the Docker services extension (/docs/docs/roadmap/docker-services.md, ADRs 0067 to 0069). It is worked **inside Phase 4** by the Phase 4 queue owner at the points marked "DS" in `phase-4/README.md`: Stage A before P4-028 if database tooling is approved, otherwise after P4-035; Stages B and C after P4-036; Stages D and E after P4-039. DS-023 waits for the owner's runtime decision. The Docker work is optional and never blocks the critical path. This approval is of the plan and direction only; it does not interrupt Phase 3 or the native frontend queue. Identifiers use the prefix DS.

### Extension management queue (owner approval 2026-12-11)

`extension-management/` holds EM-001 to EM-018 and EM-005A to EM-005C for extension management and platform modularity (/docs/docs/roadmap/extension-management.md, ADRs 0070 to 0072 accepted with amendments, ADR 0073 accepted with clarifications). Stage A (EM-001 to EM-006 with EM-005A to EM-005C) runs after the owner clears the Phase 3 stop that follows package 025 and before 026, by the Phase 3 queue owner; its native parts go into NF-019, NF-022 and NF-023. Stages B and C (EM-007 to EM-016) run in Phase 4 before P4-035 (see `phase-4/README.md`). Stage D (EM-017, EM-018) is accepted (2026-12-31) as an experiment that is off in every product build; switching it on needs the six conditions in /docs/docs/roadmap/extension-management-validation.md#em-018-gates.

### Agentic operation queue (owner approval 2026-12-12)

`agentic/` holds AG-001 to AG-019 for agent sessions and controlled agentic debugging (/docs/docs/roadmap/agentic-operation.md; ADR 0076 accepted in principle, ADR 0077 direction accepted in principle, both formally decided at AG-006). It is worked **inside Phase 4** by the Phase 4 queue owner at the points marked "AG" in `phase-4/README.md`: Stages A and B after P4-001 and before P4-026, P4-027, P4-033 and P4-034; Stage C after P4-034, with AG-016 after DS-016 and AG-018 only if database tooling is approved. Phase 3 036 is unchanged. AG-002's session-addressed debugger refactor may land earlier in Phase 3 only with the Phase 3 queue owner's agreement and without agent access or a security policy change. The AI debugger-control exclusion stays in force until AG-006, and agentic debugging reaches normal sessions only after AG-012. Identifiers use the prefix AG; commits `agentic(AG-NNN): …`.

`agentic-workbench/` holds AW-001 to AW-014 for the unified agentic workbench: generic tab types and surface contributions, persistent conversations, the Sessions and Agents tool windows and conversation tabs, and Sorite AI as a bundled extension (/docs/docs/roadmap/agentic-workbench.md; ADRs 0080 to 0082 accepted in principle 2026-12-12, formally at AW-010). It is worked **inside Phase 4** by the Phase 4 queue owner at the points marked "AW" in `phase-4/README.md`, building on the AG queue and never changing its gates. Identifiers use the prefix AW; commits `workbench(AW-NNN): …`.

### First-party extensions queue, Phase 4E (owner request 2026-12-19)

`phase-4e/` holds Phase 4E: extensions that Sorite builds and ships itself as first-party support, between Phase 4H and Phase 5. The owner supplies extension ideas over time and each becomes one package (P4E-002 onward, from `phase-4e/TEMPLATE.md`); P4E-001 opens the phase and P4E-900 closes it with the owner's acceptance. Every package uses the approved extension platform (ADRs 0055, 0070 to 0074, 0078) and the bundled, compiled-in pattern of `sorite.rainbow-brackets` and `sorite.ai`. No executable extension runtime is chosen or depended on without the owner's separate approval after P4-036. Product documentation with real screenshots is a completion requirement. Adding a package is planning only and does not interrupt the Phase 4, 4H or other queues. Identifiers use the prefix P4E; commits `phase4e(NNN): …`, planning commits `phase4e(plan): …`.

### Checkpoint protocol

At every package marked as a checkpoint, stop and record in the phase ledger:

- a review of the implementation completed since the last checkpoint;
- the full applicable CI and regression results, including the extended tier on Linux, macOS and Windows;
- a security and correctness assessment;
- cross-platform validation, labelled CI runner, virtual machine or physical hardware;
- the updated language compatibility matrices;
- performance measurements where relevant, with environment, compared with the previous checkpoint;
- experimental archives built from the checkpoint commit (run artefacts only);
- documented limitations and unresolved findings;
- the owner decisions needed for any material deferral or architectural change.

Do not continue until the owner approves. No critical correctness, security or data-loss issue may be carried past a checkpoint.

### Checkpoints

- 013E: Toolchain subsystem, compatibility matrices and the ecosystem crate split (ADR 0042, extracted in 013D) are reviewed here, before 014–017 consume them.
- Phase 3 also keeps its existing stops after 018, 025, 030, 035, 036 and 039.
- 013E additionally: Phase 3A Stage A (PF-001 to PF-003) and the formal acceptance of ADRs 0055 to 0057.
- PF-010: Phase 3A Stage B (events, access, ownership, execution-target foundation, commands, proposals, capabilities, presentation) against the PF-001 baseline, before 014 and before the native frontend packages that consume it rely on the shapes.
- PF-016: end of Phase 3A, before 018.
- UI-008: the unified frame (tokens, components, shell, toolbar, notifications, retrofitted views) against the reference and the UI-001 baseline, before more views are built on it.
- P4-006: Indexing foundation (001–006): storage choice, coordinator behaviour under load, correctness of invalidation and measured cost on the corpus.
- P4-010: Project model and lifecycle (007–010): evaluated-model security, cross-platform project discovery and updated compatibility matrices.
- P4-015: Navigation and refactoring (011–015): data-safety of workspace transactions, provider coverage and honest capability reporting.
- P4-022: Inspections, search and framework intelligence (016–022): compatibility matrices fully refreshed and capability claims audited against evidence.
- P4-027: Editor, testing, profiling and debugging maturity (023–027): regression review against Phase 3 behaviour and updated measurements.
- P4-034: Database (if approved), differentiation features and AI (028–034): security review of new data flows and owner confirmation of which experimental features stay enabled.
- P4-043: End of Phase 4. Phase 4H does not start without the owner's approval.
- P4H-008: Core efficiency experiments (001–008): review of evidence, adopted and rejected changes, and regression results before the wider-system packages.
- P4H-014: System-level hardening (009–014): security and data-integrity findings resolved or explicitly accepted by the owner.
- P4H-017: End of Phase 4H. Phase 5 does not start without the owner's approval.
- P4E-900: End of Phase 4E (first-party extensions); more checkpoints may be added as packages arrive. Phase 5 does not start without the owner's approval.
- P5-005: Design system and workbench frame (001–005): visual direction, accessibility of the shared components and regression infrastructure confirmed by the owner before the views are rebuilt on them.
- P5-011: Explorer, docks, settings and development tools (006–011): workflow review on the corpus and owner review of any proposed design deviations.
- P5-017: Editor, views, onboarding and accessibility (012–017): cross-platform evidence and remaining accessibility gaps reviewed with the owner.
- P5-020: End of Phase 5. The final integrated acceptance follows only with the owner's approval.
- DS-006, DS-010, DS-016, DS-022: Docker services stages A, B, C and D/E (see `docker-services/README.md`); while one waits, Phase 4 packages that do not depend on it continue.
- AG-006, AG-012, AG-019: agentic operation stages A, B and C (see `agentic/README.md`); while one waits, Phase 4 packages that do not depend on it continue.
- AW-010, AW-014 (and AW-012's decision request): unified agentic workbench (see `agentic-workbench/README.md`); while one waits, Phase 4 packages that do not depend on it continue.
- EM-006, EM-013, EM-016, EM-018: extension management stages A, B, C and D (see `extension-management/README.md`). EM-006 sits between Phase 3 packages 025 and 026; EM-013 and EM-016 before P4-035.
- FINAL-001: End of the planned programme. Further work is ticket-driven.

### Parallel track: frontend feasibility (owner request 2026-12-09; closed)

Historical. The experiment led to ADR 0044 and the native frontend queue; since 2026-12-17 the native workbench is the default desktop IDE ([ADR 0098](/docs/docs/adr/0098-verification-policy-and-frontend-roles.md)). The original note follows. A bounded experiment on a native workbench and editor runs beside these queues on its own branch; its specification is /docs/docs/roadmap/frontend-feasibility.md. It changes nothing in the product, the default frontend or ADR 0029. Its final decision gate comes before Phase 3 package 035 and before Phase 5. Do not merge experiment code into this branch before a gate decision.
