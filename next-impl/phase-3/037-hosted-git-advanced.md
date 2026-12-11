# 037 — Hosted Git integration and outstanding advanced features

Priority: P2. Depends: 008, 009, 010, 019, 027, 031, 035, 036.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 037 and global invariants. Skills: security,integration-testing,architecture. Inspect starting points (not exhaustive): Git service, shared auth/network; docs validation ledger.

## Implementation requirements

Hosted services are a separate layer over a VCS provider (GitHub/GitLab over the Git provider), not part of the provider contract. Initial GitHub/GitLab pull/merge request browsing, diffs and explicitly authorised interactions, no full hosting client; secure credential storage, endpoint validation, no implicit remote publishing. Audit every P2 item in this spec (native debugger, hot reload, continuous testing, advanced profiler, optional desktop/distribution features) and implement applicable outstanding items or retain explicit maintainer-approved deferral with rationale, dependency and follow-up. Never silently treat P2 as removed; do not rework completed tasks unnecessarily. Distribution-specific options in 038.

## Acceptance and tests

Local API fixture for browse/diff/authorised interactions, no personal credentials, no auto network; coverage matrix of every P2 requirement and actual owner approval for each deferred item.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). This package introduces or extends a capability contract, so: the contract has a provider trait and a registry following ADR 0051; the first-party implementation registers through it; a synthetic second registrant is used in tests; views and status items are registered in the presentation registry; state changes are reported as invalidations (ADR 0052), never by a new fingerprint; commands are registered with handlers; every provider method declares an access class, and the caller's restrictions hold through nested calls (ADR 0053); writes go through the unified proposal (ADR 0058); new state lives in a subsystem that owns it (ADR 0054). Nothing contributed runs on the typing or rendering path. Load the platform-contracts skill. Depends on Phase 3A Stage C (PF-016 accepted). Hosted Git is an integration provider; all network access goes through the single outbound module and redaction module (PF-012).

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. The view is built once, natively, on the unified shell (after UI-008 and NF-018); the WebView workbench is not extended. **Place: sections of the version-control tool window and the branch selector (U10, U5).** Hosted-provider state (pull requests, checks) reports through the notification service; credentials stay in the secure store.
