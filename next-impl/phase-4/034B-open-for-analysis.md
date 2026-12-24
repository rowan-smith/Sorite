# P4-034B — Shared open-for-analysis leases and bounded development-session limits

**Task identifier:** P4-034B. **Phase:** Phase 4. **Priority:** P1. Approved by the owner on 2026-12-24 with the acceptance of P4-034A (ledger /docs/docs/roadmap/phase-4-validation.md#p4-034a-owner, ADR 0112 owner decision).

## Objective

Let internal and external agents analyse a file semantically (definitions, references, hover, symbols, diagnostics) without opening a visible editor tab. Also evaluate configurable development-session operation limits, so that realistic dogfooding is not needlessly cut off by the 24-call cap.

## Placement and dependencies

After EM-016 (owner checkpoint C), before P4-035. Depends on P4-034A.

## Requirements

- **Open for analysis.**
  - Reuse the existing document model, language-service manager and semantic readiness. An analysis lease opens the document in the core without a tab, and the lease is the only owner.
  - Language-server instances are reused, never started per lease. There is no AI-specific document store or semantic backend.
  - Leases are bounded: a count per session and in total, a size, an expiry, and cancellation. Expiry or cancellation closes the document (didClose) unless another owner holds it. Reclamation is tested.
  - Workspace trust, sharing permissions and execution restrictions apply exactly as for the agent's other reads. External agents still need the explicit sharing grant.
  - One Query-class capability in the shared tool registry, so the MCP projection and internal agents get it the same way.
- **Development-session limits (evaluation).**
  - Measure realistic dogfooding workflows against the 24-call and 10-minute caps. Propose configurable limits for development sessions only (the dev-agent bridge and the CLI fallback), with hard ceilings, deadlines, cancellation and resource budgets kept.
  - Do not change the production default without a separate owner decision.
- **Tests.** Lease lifecycle (open, use, expire, cancel, reclaim); no tab is created; a shared server is reused; refusal without trust or sharing; parity between internal and MCP dispatch; bounded counts.

## Exclusions

No production MCP exposure, no inbound tool integration, no extension runtime, no wider execution authority.

## Completion

Follow AGENTS.md and /.skills/README.md (ai-integration, ide-dogfooding, platform-contracts, security, concurrency-testing). Record evidence in the Phase 4 ledger. Commit as `phase4(034B): …` and delete this file and its README line in the same commit.

## Finding from EM-016 (2026-12-24)

`sorite.tests_results` can wait for a run to settle (one operation), but the debugger's `stops` read cannot: after a resume, an agent has to ask again until the stop arrives, and every ask counts against its operations budget. Evaluate the same event-driven wait for stop reports together with the session limits here. Do not raise the budget instead.

## Amendment 2026-12-24: owner requirements

Source: ledger extension-management-validation.md#em-016-owner.

- **Leases:** one authoritative document snapshot; no visible tab; no second document store or semantic backend; shared language servers; analysis stays revision-safe when a file changes on disk; an unsaved editor document is analysed as it is in the editor; lease count, file size, lifetime and resources are bounded; cancel, expiry and reclamation; existing trust, sharing and execution permissions. Internal AI and external agents get it through the shared registry alike.
- **Waiting:** extend the test-result wait to debugger stop reports, through one shared mechanism, and evaluate which other asynchronous operations benefit. Pending operations are cancellable and have a deadline; no repeated polling.
- **Development-session limits:** evaluate configurable budgets with realistic dogfooding workloads. Hard ceilings and security checks stay. Production defaults do not change without separate approval.

## Amendment 2026-12-25: implementation safeguards

Clarify the approved EM-016 requirements (no expansion of authority).

- Canonical document identity, including aliases and overlapping roots, precedes lease acquisition. Reuse any live editor buffer, including unsaved edits; multiple leases and an editor may share ownership. Acquire/release atomically on the owner. Releasing a lease must not send didClose or discard edits while another owner remains. Preserve normal unsaved-versus-disk conflict handling; do not overwrite either version. Context/revision-bind results and evidence; refuse stale or unverified answers. Use watcher/project generations for edits, rename, deletion, replacement and configuration changes. Bound document bytes, lease counts, outstanding work, expiry and retained caches; reclaim on final release, run end, disconnect, revocation, disable or failure. Test editor opening/closing during a lease, two leases, alias, unsaved buffer, filesystem changes, readiness restart and late answers. No blocking owner-thread I/O or additional polling.
- Close P4H-018's independent-copy mismatch through an explicit dev-only mode for the same operator-authorised disposable trial root used by the agent. Bind that root to the trial/session and existing trust/sharing grants. Keep default disposable-copy behaviour; the trial runner owns the shared root and cleanup, and the adapter must not delete or rewrite caller-owned directories on disconnect. Reject canonical checkout, non-trial roots, aliases/escapes, hidden tests, harness and secret access. Private IPC, read-only MCP catalogue and existing permissions stay. Deterministic parity checks must observe agent-side edits, renames, deletions and project configuration changes in subsequent Sorite queries, with correct invalidation/readiness, no second copy, no stale success and clean teardown. If not safe, block model comparisons rather than bypass controls.
- Debugger pending waits bind to the authorised session, operation and stop generation, never a previous stop. Handle stop-before-registration, coalesced/delayed/reordered events, terminate, timeout, cancellation and revocation. One admitted wait consumes one operation; no extra debuggee action or privilege. Test delayed frames under load with unchanged budgets.
- Evaluate dev-only budget options with realistic multi-file scripts and record operation counts, waiting time, effective ceilings for calls/time/bytes/concurrency, cancellation and clear exhaustion reasons. No reconnect trick or unbounded reset. Any increase outside approved limits needs an owner decision. Record same-dispatch MCP/CLI evidence and actual client limitations.
