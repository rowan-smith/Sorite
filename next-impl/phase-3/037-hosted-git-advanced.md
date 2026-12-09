# 037 — Hosted Git integration and outstanding advanced features

Priority: P2. Depends: 008, 009, 010, 019, 027, 031, 035, 036.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 037 and global invariants. Skills: security,integration-testing,architecture. Inspect starting points (not exhaustive): Git service, shared auth/network; docs validation ledger.

## Implementation requirements

Hosted services are a separate layer over a VCS provider (GitHub/GitLab over the Git provider), not part of the provider contract. Initial GitHub/GitLab pull/merge request browsing, diffs and explicitly authorised interactions, no full hosting client; secure credential storage, endpoint validation, no implicit remote publishing. Audit every P2 item in this spec (native debugger, hot reload, continuous testing, advanced profiler, optional desktop/distribution features) and implement applicable outstanding items or retain explicit maintainer-approved deferral with rationale, dependency and follow-up. Never silently treat P2 as removed; do not rework completed tasks unnecessarily. Distribution-specific options in 038.

## Acceptance and tests

Local API fixture for browse/diff/authorised interactions, no personal credentials, no auto network; coverage matrix of every P2 requirement and actual owner approval for each deferred item.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
