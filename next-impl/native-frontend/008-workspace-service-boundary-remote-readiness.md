# NF-008 — Workspace service boundary and remote readiness

**Task identifier:** NF-008. **Queue:** native frontend migration. **Priority:** P0.

## Objective

Fix the frontend's side of the boundary to workspace services so that WSL, SSH and development-container workspaces can be added later without reworking views, and prove it with a synthetic remote-like workspace.

## Relevant architectural context

ADR 0044 section 7 sets the constraints: split below documents; environment-aware paths; document identities; revision synchronisation; unsaved changes; asynchronous services; reconnection; the editor never waits on a workspace operation. Remote development itself is not built here (Phase 4 P4-039 assesses it).

## Dependencies and prerequisites

NF-007.

## Existing implementation to inspect or reuse

`ide-core` roots.rs (root ids and labels), documents (ids, revisions), the session host's command and event types (apps/desktop-web/session-host/src/protocol.rs, contract.rs); crates/ide-vcs synthetic provider tests as the pattern for a synthetic implementation; docs/docs/architecture/files-and-search.md.

## Functional requirements

- Resource identity used by the model and views: an environment plus a path in that environment's own form. Display, comparison, joining and relativising go through one place; no bare local paths, separators or case assumptions in `ide-workbench` or views.
- Document identity independent of local paths; two environments may hold the same path.
- Every service request about a document carries its revision; stale results are dropped or rebased by the core.
- Save is asynchronous and can fail or be delayed; the buffer stays dirty until the written revision is confirmed; unsaved changes and recovery data stay local.
- A service facade pattern for views: request, pending, result or error, cancel, timeout; plus connection state (connected, degraded, disconnected, resynchronising).
- A synthetic workspace for tests only: configurable latency, failures, dropped connection and return, a non-local path form (for example a Windows-style path on a Unix host).
- A lint or test that fails when `ide-workbench` or a view uses `std::fs`, `std::process`, `canonicalize` or path separators directly.
- List what in `ide-core` today assumes a local workspace, as input to P4-039; request changes, do not make them here.

## Architectural and integration requirements

- No transport, agent or protocol is built.
- The session host's command and event types are recorded as the candidate workspace contract; do not delete or fork them.

## Ownership and coordination

These touch code owned outside this queue. Follow the ownership table of the specification: write the request in the ledger, agree it, and do not change shared crates unilaterally.

- Any change to core identities or events: Phase 3 queue and the foundational review.
- P4-039 (remote development assessment) takes this package's list as input.

## Performance and resource requirements

- Every queue, cache, job and buffer has a stated bound and overload behaviour.
- Nothing runs or polls while a view is hidden or the feature is unused; a hidden view builds nothing (assert with the model's counters).
- The editor never waits synchronously on a workspace service; every service call is asynchronous with cancellation, a pending state and a timeout.
- Measurements are advisory, recorded with the full conditions the specification lists (display resolution, scale, refresh rate, renderer, workload, physical or virtual); no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust, per-root permissions, sharing rules and approvals stay enforced in the core; this package adds no path around them and keeps every prompt the WebView workbench has.
- Confirmations are first-party modal dialogs: worded by the asking code, Cancel by default, one at a time, refused in unattended runs.
- Untrusted input (file content, tool output, provider replies) is size-, depth- and time-bounded; fonts are never loaded from a workspace.
- No workspace-controlled code or configuration is executed without the execution permission.

## Platform compatibility requirements

- Linux x86_64 (X11 and Wayland), Windows x64, macOS arm64 and x64 build and test in CI from this package on.
- Record which evidence comes from CI runners, virtual machines and physical machines; never claim a platform that was not exercised.
- Where physical hardware, a platform, assistive technology or a tester is unavailable, add a row to the pending verification table in the ledger and continue; do not block and do not claim.

## Exclusions and scope boundaries

- No general-purpose toolkit work: a widget the workbench needs is in scope; layout engines, styling systems and widget sets for their own sake are not. Stop and ask the owner if the package seems to need one.
- No change to the WebView workbench (`apps/desktop-web`) except fixes agreed with the Phase 3 owner; it stays the default, buildable and tested.
- No stand-alone feasibility investigation; a concrete blocker is investigated inside this package and reported.
- No merge to main, force-push, tag, release, signing or publication.

## Required automated and manual tests

- Model and facade tests against the synthetic workspace: nothing blocks, pending and stale states appear, reconnection resynchronises by revision, unsaved text survives a lost connection.
- The forbidden-API check runs in the fast tier.

## Measurable acceptance criteria

- Typing latency in the editor is unchanged with the synthetic workspace set to 2 s latency and to disconnected.
- The forbidden-API check passes for the model and all existing views.

## Required documentation and ADR updates

- Architecture page: workspace service boundary and remote readiness.
- Backlog and P4-039 cross-references.
- Ledger section for NF-008.
- Limitations page where behaviour differs from the WebView workbench.

## Known risks and limitations

- Over-design: build only the identities, the facade and the synthetic workspace; no speculative protocol.
- egui, Parley, AccessKit and winit change between releases; pin versions and record upgrades in docs/docs/development/dependencies.md.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file, ADR 0044 and the sections of /docs/docs/roadmap/native-frontend-migration.md this package names. Load only the skills named here: architecture, rust-engineering, integration-testing, concurrency-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for NF-008 to the ledger /docs/docs/roadmap/native-frontend-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with their conditions, parity lines closed, pending verification rows added or cleared, limitations and unverified behaviour.
- Commit as `nf(008): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Shared contracts are defined by Phase 3A and built by the Phase 3 queue owner; this package consumes them and defines none. Owner requirement: no duplicate abstractions. The execution-target foundation is brought forward as PF-006A (Stage B). This package uses `ExecutionTarget`, `ResourceId` with `Place` (workspace, loose file, application file), `DocumentId`, `ContractError::Disconnected` and `Interrupted`, and `Invalidation::Target` and `Resync` from `ide-contracts` (PF-002), and the latency and disconnection test target from PF-006A as its only synthetic workspace. It defines no target, identity or error type of its own. If it starts before PF-002 or PF-006A exist, its stand-in implements those exact shapes from /docs/docs/architecture/platform/interfaces.md and is deleted when they land. Reconciled with ADR 0057: local unsaved editing state is immediately responsive and authoritative for the user's pending edits; remote persistence, semantic synchronisation, conflict resolution and broader document authority remain with P4-039.
