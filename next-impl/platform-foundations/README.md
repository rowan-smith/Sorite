# Platform Foundations (provisionally Phase 3A): execution queue

**Status: approved by the owner on 2026-12-10; not started.** Prepared from the Platform Architecture and Extensibility Audit (/docs/audits/platform/, kept as a dated historical record). ADRs 0050 to 0054 and 0058 are accepted with clarifications. The direction of ADRs 0055 to 0057 is approved and their formal acceptance is decided at the 013E checkpoint. This queue is part of the master order in /next-impl/README.md. **PF-001 begins when the current Phase 3 package reaches a safe integration point** (committed, pushed, tests passing, nothing half-migrated).

No executable extension runtime, remote transport, external AI protocol or SDK licence may be selected by any package here; each needs the owner's separate approval. Marketplace, distribution, signing and revocation are deferred. AI control of the debugger stays excluded.

Canonical specification: /docs/docs/architecture/platform/ (overview, crates, shared contracts, interface definitions, extension platform, AI platform, remote development, security model, performance budgets). Plan, traceability for all 34 audit recommendations, reconciliation with the other queues and the owner decisions: /docs/docs/roadmap/phase-3a.md. Proposed decisions: ADRs 0050 to 0058. Evidence ledger: /docs/docs/roadmap/phase-3a-validation.md (created by PF-001). This directory is a temporary operational queue; permanent documentation lives under /docs/docs/.

Sources used to write the queue: Phase 3 branch `claude/project-thread-yyz7ay` at `60f625a`; audit pin `31db36c`; the native frontend plan at `ada8ea8` (ADR 0044 as amended by the owner, queue NF-001 to NF-029), since merged into the working branch at `e37d5bc`; `main` at `77b2f93`.

## Who executes it

Phase 3A changes `ide-core` and the crates below it. Those are owned by the Phase 3 queue, so these packages are executed **by the Phase 3 queue owner, interleaved with Phase 3 at the positions below**, never by a second worker in parallel on the same crates. The native frontend queue consumes the results and does not define shared contracts (see "Ownership and coordination" in the roadmap page).

## Position in the programme

| Stage | Packages | Runs |
|---|---|---|
| A | PF-001 to PF-003 | After Phase 3 013C, before 013D. PF-003 is a document and may run any time before 013E. |
| B | PF-004 to PF-010, including PF-006A | Directly after the 013E checkpoint, before 014. |
| C | PF-011 to PF-016 | After 017, before 018. PF-012 also needs 013C; PF-011 needs 013D. |

The owner approved this sequencing on 2026-12-10.

## Worker protocol

1. Read AGENTS.md, /.skills/README.md, this README and **only the lowest remaining numbered file** in this directory, then the architecture pages and ADRs that file names, and the skills it names.
2. Check the file's prerequisites against the ledgers and the code. The repository is the source of truth: names in a package are proposals unless marked existing. Reuse what exists and do not repeat delivered work. If the code has moved since the sources above, record the difference in the ledger before starting.
3. A package follows the accepted text of the ADRs it names, including the owner clarifications at the end of each. A package that names ADR 0055, 0056 or 0057 starts only after that ADR's formal acceptance at the 013E checkpoint, except PF-006A, which implements only what the approved direction of ADR 0057 and ADR 0044 already agree on. If an ADR is changed at acceptance, the package file is corrected first.
4. Implement the smallest cohesive change that meets every requirement, with error paths, tests and canonical documentation. Behaviour is unchanged unless the acceptance criteria say otherwise; the existing suites are the oracle.
5. Run the checks below and record exact commands and real outcomes in the ledger. Never invent a result. Never weaken a test, a bound or a security control to pass.
6. Commit as `pf(NNN): ...` and delete the completed file and its line below in the same commit. A blocked package keeps its file with a blocker note; stop work that depends on it and tell the owner.
7. Stop at every checkpoint marked below and wait for the owner. No merge to main, force push, tag, release, signing or publication.
8. Fetch and fast-forward before committing; other planning threads push documentation to the working branch.

## Checks

- Rust: `cargo fmt --all -- --check`; `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked` for affected crates, and the whole workspace for PF-002, PF-004 to PF-006 (flags as CI uses them).
- WebView workbench and session host, when touched: in `apps/desktop-web` run `npm ci`, `npm run check`, `npm test`, `npm run build`, then the locked cargo clippy and tests in `src-tauri` and `session-host`. Commit all three lockfiles when dependencies change. Never run a formatter over `apps/desktop-web`.
- Classify new test targets in `tools/ci/test-tiers.toml`; a new crate also updates `tools/ci/test_selection.py`.
- Other operating systems run in the extended tier at checkpoints and for packages whose acceptance criteria name them.
- Docs: `cd docs && npm ci && npm run build`. Never commit generated output.
- Performance numbers are advisory and are never a CI, merge or release gate. Deterministic invariant tests (I-1 to I-10) may gate. Budgets B-2 to B-4 are provisional until PF-001 establishes the baseline.
- Missing physical hardware never blocks a package: record a pending-verification row in the ledger with what was measured instead, and continue. Never claim a platform or a number that was not exercised.

## Invariants

The Phase 3 invariants in /docs/docs/roadmap/phase-3.md still hold. In addition, from the platform specification:

- No synchronous extension, AI, adapter or observer callback on the typing or rendering path. Typing stays a direct call.
- Every entry into the core has a caller and an access class, checked in one place. AI and extensions cannot bypass workspace trust, permissions, transaction validation or user approval.
- First-party features register through the same registries as any other contributor, with native handlers and no isolation overhead.
- Contracts carry owned, serialisable data; calls are asynchronous, cancellable, deadline-bound, size-bound and tied to a revision or generation.
- Events are coarse, coalesced and content-free.
- No universal service locator, generic event bus, dependency-injection framework or asynchronous runtime. No new crate unless the package says so.
- Caller identity, origin and access class are established by the trusted host, never by request data, and the originating caller's restrictions hold through nested calls, delegated commands and first-party handlers.
- Mixed text and filesystem changes are never described as atomic; ordering, partial failure, rollback, journalling and recovery follow ADR 0058.
- Event delivery is bounded, overflow resynchronises reliably, and results are revision-aware.
- Extension grants attach to a verified installation identity and provenance, never to a self-declared name.
- Untrusted extension content keeps an enforceable security boundary on every platform; containment is never weakened for an embedding limitation.
- `ide-contracts` stays a minimal leaf; runtime objects and wire types stay apart; internal types are not public extension contracts.
- Phase 3A does not supersede the separate investigation into language-service memory, persistent semantic intelligence, indexing, background resource coordination and allocation efficiency.
- No executable extension runtime, external AI protocol, remote transport or SDK licence is selected by any package here.
- The WebView workbench stays buildable and working; after 013E it receives fixes only. The egui application stays buildable.

## Order

- PF-001: Baseline, reconciliation and ledger (`001-baseline-reconciliation-ledger.md`; depends: owner approval of the plan; size S; R-24, R-26)
- PF-002: The `ide-contracts` crate (`002-ide-contracts-crate.md`; depends: PF-001; size M; R-05)
- PF-003: Executable runtime evaluation, SDK requirements and licensing questions (written) (`003-runtime-evaluation-sdk-requirements.md`; depends: PF-001; size M; R-03 (part one), R-15, R-28)
  - **Checkpoint: Stage A is reviewed at the Phase 3 013E checkpoint**, together with ADR 0042 and the owner's pass over ADR statuses. PF-001 and PF-002 must be complete before Phase 3 013D starts; PF-003 before 013E.
- PF-004: Typed invalidation events from the core (`004-core-invalidation-events.md`; depends: PF-002; Phase 3 013E; size M; R-02)
- PF-005: Caller identity and access classification (`005-caller-identity-access-classes.md`; depends: PF-002; size M; R-06)
- PF-006: Subsystem ownership and lifecycle inside the core (`006-subsystem-ownership.md`; depends: PF-004, PF-005; size L; R-13, R-16, R-23)
- PF-006A: Execution-target foundation and the remote-readiness test target (`006A-execution-target-foundation.md`; depends: PF-002, PF-004, PF-006; shapes confirmed with NF-008; size S; R-19 part, owner requirement 1)
- PF-007: Command handler registry (`007-command-handler-registry.md`; depends: PF-005, PF-006; size M; R-01, R-07)
- PF-008: Unified plain-data proposals (`008-unified-proposals.md`; depends: PF-002, PF-005; size M; R-12)
- PF-009: Capability registry: queries, tools and context sources (`009-capability-registry.md`; depends: PF-005, PF-006, PF-008; size L; R-01, R-08, R-22)
- PF-010: Presentation registry and declarative views (`010-presentation-registry.md`; depends: PF-004, PF-007, PF-009; shapes agreed with NF-007; size L; R-01, R-09)
  - **Checkpoint: stop for owner review.** Stage B (004 to 010): events, access, ownership, commands, proposals, capabilities and presentation, with budgets B-1 to B-8 compared with the baseline. Phase 3 014 and the native frontend packages that consume these (NF-007, NF-008) proceed on the reviewed shapes.
- PF-011: Provider header, supervised services and execution targets (`011-providers-services-targets.md`; depends: PF-002, PF-006, PF-006A; Phase 3 013D; ADR 0057 formally accepted; size M; R-01, R-17, R-19)
- PF-012: One outbound client and one redaction module (`012-outbound-client-redaction.md`; depends: PF-005; Phase 3 013C; size M; R-18)
- PF-013: Manifest format 4: permissions, activation, version ranges, ids and settings schema (`013-manifest-format-4.md`; depends: PF-005, PF-007, PF-010, PF-011; ADR 0055 formally accepted; PF-003 read; size L; R-10, R-23, R-26, R-27)
- PF-014: Declared protocol adapters for user-installed language servers and debug adapters (`014-declared-protocol-adapters.md`; depends: PF-011, PF-013; Phase 3 013E; size M; R-11)
- PF-015: AI platform registries and the interoperability seam (`015-ai-platform-registries-interop-seam.md`; depends: PF-004, PF-009, PF-012; ADR 0056 formally accepted; size L; R-20, R-21, R-30, R-31)
- PF-016: Phase 3A checkpoint (`016-checkpoint.md`; depends: all; size S; all)
  - **Checkpoint: stop for owner review.** Phase 3 018 does not start before the owner accepts it.

## If an ADR changes at the 013E checkpoint

If ADR 0055, 0056 or 0057 is changed or rejected at formal acceptance, the packages naming it (PF-011, PF-013, PF-014, PF-015 and the tail of PF-006A) are corrected or re-planned before any dependent package starts.
