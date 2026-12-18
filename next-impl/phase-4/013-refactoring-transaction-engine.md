# P4-013 — Refactoring transaction engine and safety

**Task identifier:** P4-013. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P0.

## Objective

Provide the shared machinery every refactoring uses: preview, conflict and revision validation, approval, coordinated multi-document application, workspace-wide undo and rollback.

## Relevant architectural context

Phase 4 spec 6.2. Shared edit transactions (ADR 0016), reviewed resource transactions (ADR 0032) and `EditProposal` exist. Saving a multi-file change is per file and can partly fail.

## Dependencies and prerequisites

P4-011.

## Existing implementation to inspect or reuse

ide-core edit transactions, resources.rs, apply_reviewed_with_resources, history.rs; DiffView in the WebView.

## Functional requirements

- A refactoring session: gather edits from one or more providers, validate every base revision and disk stamp, detect overlapping and conflicting edits, summarise affected files and symbols.
- Preview with per-file and per-change inclusion; ambiguous or destructive changes need explicit approval.
- Apply as one undoable workspace transaction covering text and resource operations; redo supported.
- Failure handling: in-memory application is atomic; on-disk steps use atomic replace per file, a journal, and a recovery action that completes or reverts after a crash.
- Unsaved changes in affected documents are preserved and never overwritten by disk state.
- Cancellation at every phase.

## Architectural and integration requirements

- Extends the existing transaction types; no parallel mechanism.
- Textual fallbacks are a separate, labelled operation type and never presented as semantic.

## Performance and resource requirements

- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Edits outside the roots or into ignored or protected paths need explicit approval; path checks reuse workspace_fs.
- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No individual refactorings (P4-014).

## Required automated and manual tests

- Property tests for conflict detection and undo and redo round trips.
- Crash injection between file writes and recovery.
- Concurrent external modification during apply.
- Dirty buffer preservation.

## Measurable acceptance criteria

- After any injected failure the workspace is either fully changed or recoverable to its prior state by one action, and no unsaved change is lost.

## Required documentation and ADR updates

- Proposed ADR: workspace refactoring transactions.
- architecture/history-and-file-operations.md.

## Known risks and limitations

- True cross-file atomicity is impossible on common filesystems; the recovery semantics are documented.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: rust-engineering, property-based-testing, concurrency-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-013 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(013): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-10: platform foundations

Approved by the owner on 2026-12-10 (Phase 3A; /docs/docs/roadmap/phase-3a.md; specification /docs/docs/architecture/platform/). Builds on the unified proposal (PF-008, ADR 0058) and adds no further proposal shape. Mixed text and filesystem refactorings follow its ordering, partial-failure, rollback, journalling and recovery rules and are never described as atomic.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: refactoring preview as a bottom-dock tab with diffs in the editor workspace; confirmation through the shared modal (U14, U8).** Progress and rollback outcomes go through the notification service.
