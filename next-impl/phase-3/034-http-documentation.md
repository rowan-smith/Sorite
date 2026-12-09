# 034 — HTTP development client and documentation viewer

Priority: P1. Depends: 005, 013, 028.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 034 and global invariants. Skills: security,integration-testing,accessibility-testing. Inspect starting points (not exhaustive): ide-core network/permissions; supporting-file providers; WebView documentation and HTTP panels.

## Implementation requirements

Integrated .http requests methods/headers/body, environment/private secret refs, explicit run/cancel, response status/headers/body/timing, JSON/text rendering, bounded history/storage, copy/export. No automatic execution, unsafe redirects/credential forwarding, unintended network destination or secret logging. Documentation local project Markdown/API/signatures/symbol and dependencies, use safe shared Markdown preview, explicitly requested external retrieval, sanitize HTML, no scripts. No full API management.

## Acceptance and tests

Local HTTP fixture GET/POST/error/redirect/large/stall, cancellation and credential redaction, no execution on open; documentation navigation/preview and unsafe active content refused.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). This package introduces or extends a capability contract, so: the contract has a provider trait and a registry following ADR 0051; the first-party implementation registers through it; a synthetic second registrant is used in tests; views and status items are registered in the presentation registry; state changes are reported as invalidations (ADR 0052), never by a new fingerprint; commands are registered with handlers; every provider method declares an access class, and the caller's restrictions hold through nested calls (ADR 0053); writes go through the unified proposal (ADR 0058); new state lives in a subsystem that owns it (ADR 0054). Nothing contributed runs on the typing or rendering path. Load the platform-contracts skill. Depends on Phase 3A Stage C (PF-016 accepted).
