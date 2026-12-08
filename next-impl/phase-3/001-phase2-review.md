# 001 — Phase 2 and 2.5 handoff review

Priority: P0. Depends: baseline review.

Read parent phase-3 README, AGENTS.md, canonical /docs/docs/roadmap/phase-3.md section 001 and global invariants. Skills: architecture,code-review,security,concurrency-testing,cross-platform-testing,performance. Inspect starting points (not exhaustive): crates/ide-core; ide-process; ide-languages; ide-debug; ide-ai; ide-terminal; apps/desktop-web/session-host; docs/docs/roadmap/phase-2-hardening.md; phase-2-5h.md; ADR 0029.

## Implementation requirements

Reconcile Phase 2 acceptance, hardening and Phase 2.5H against actual current code and CI. Preserve ADR 0029: WebView production/default frontend, egui buildable fallback, no duplicate UI and no framework migration. Record handoff evidence and current native validation limits. The pre-existing Phase 2.5 task 014 is separately gated: do not delete or execute it under assumed approval; Phase 3 review may document the already accepted frontend decision and assess technical dependencies. Escalate any unresolved prerequisite or required owner decision. Audit safe saves (concurrent writers, directory handles, metadata/ACLs, symlink/junctions, partial disk failures), trust and nested permission scope, process startup/thread failures, Windows containment, escaped descendants and PTY cleanup, transport aggregate memory, exactly-once completion/wakeup/cancellation, revisions, debugger snapshots, AI transport abort and secrets, owner-thread bridge, hidden panel/cache lifecycle, stale docs and flaky/native tests. Fix confirmed P0 defects or stop with evidence; do not repeat fixes already delivered. Evaluate current WebView accessibility, IME, shaping, docking and measured costs, not a rewrite. Preserve H01–H10 gains and baseline data.

## Acceptance and tests

Trace each audit finding to code/test and disposition; add regression tests for actual defects, verify Linux/macOS/Windows evidence separately from physical-machine checks. Run shared core and both frontend checks as affected; review task 014 gate explicitly. Record no performance claims without measurement.

Run relevant locked Rust checks, WebView checks when affected, CI selection/classification and documentation build as specified in README; record actual results and limitations in permanent validation ledger. Update canonical docs/ADRs, delete this file in same commit only when complete. Continue to lowest remaining Phase 3 package if dependencies pass.
