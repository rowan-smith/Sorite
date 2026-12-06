# 008 — Transaction and semantic revision correctness (P1)

Review transaction.rs (plan/preflight/apply/undo, preview, resolve_in_workspace), semantics.rs, ide-languages LSP manager/client/semantic and desktop workflows. Observed plan performs synchronous reads of closed files and clones edit payloads; journal limits count, not necessarily aggregate memory. Phase 2 uses revision tickets and shared edits; verify all new paths obey them.

- Audit delayed completion, hover, diagnostics, references, rename, formatting, code actions and workspace edits across caret move/edit, close/reopen, restart, permission epoch and workspace switch. Reject stale versions, invalid UTF-16 ranges and overlapping/duplicate targets. Avoid resolving a relative/aliased target outside workspace; revalidate before apply. Do not execute arbitrary server commands.
- Ensure preview and application use matching content/version, including on-disk closed targets changed after review; selected hunks must not bypass expected-text checks. Multi-file in-memory apply/undo must be all-or-nothing; clearly report partial disk save results and retain recovery.
- Bound per-proposal file/edit/byte count, aggregate loaded content and undo memory; reject oversize proposals without partial change. Offload expensive plan preparation/read/diff while retaining final cheap validation on core owner thread. Avoid replacing correct rope snapshot architecture.
- Audit ordinary undo/redo and multi-file undo interactions, save markers and open/closed targets.

Acceptance: delayed semantic replies, invalid UTF-16 and Unicode, external disk change during preview, mixed open/closed/new target, duplicate aliases, partial accept, failed preflight/undo leaves all buffers intact, oversize proposal, AI and LSP through same engine. Preserve existing acceptance cases.
