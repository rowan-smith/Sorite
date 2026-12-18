# P4-005 — File, path and text search indexes

**Task identifier:** P4-005. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Make file lookup and text search fast in large repositories by indexing file names, paths and text, while keeping the unindexed scan as the correct fallback.

## Relevant architectural context

Phase 4 spec 3.2 and 10. Quick Open lists files by walking; Find in Files streams a scan over files and dirty buffers (ADR 0031). A text index must prove its benefit on the corpus before it is on by default.

## Dependencies and prerequisites

P4-004.

## Existing implementation to inspect or reuse

ide-core search and quick-open code, exclusions.rs, workspace_fs.rs bounded walk; session-host search commands; web search panel.

## Functional requirements

- A persistent file and path index with fuzzy matching, recency and project scoping.
- A text index (for example trigram-based) that narrows candidate files for literal and regular-expression search, then verifies with the existing matcher so results equal the scan.
- Configurable exclusions shared with the ignore service; binary and oversized files are skipped by stated rules.
- Queries stream, cancel and bound their results as today; unsaved buffers are always searched live.
- A visible state when results come from a partial index.

## Architectural and integration requirements

- Search keeps one entry point; the index is an accelerator behind it.
- The text index is enabled by default only if the corpus measurements justify its disk and memory cost; otherwise it is opt-in and the decision is recorded.

## Performance and resource requirements

- Record index size as a fraction of source size, build time, and query time against the scan for the three corpus sizes.
- No work on the UI thread or the session owner thread beyond bounded bookkeeping.
- Every queue, cache, job and output buffer has a stated bound and overload behaviour.
- Nothing runs or polls while the feature is unused or its view is hidden.
- Measurements are advisory and recorded with environment; no numeric CI gate (AGENTS.md).

## Security and data-integrity requirements

- Workspace trust and per-root permissions are enforced in the Rust host, never in the WebView.
- No workspace-controlled code or configuration is executed without the execution permission.
- No network access without the explicit consent this package defines.
- Untrusted input (files, tool output, provider replies) is size-, depth- and time-bounded.

## Platform compatibility requirements

- Linux x86_64, macOS arm64 and x64, Windows x64. Record which evidence comes from CI runners and which from physical machines; never claim a platform that was not exercised.

## Exclusions and scope boundaries

- No semantic or structural search (P4-019).
- No replace changes (P4-018).

## Required automated and manual tests

- Differential test: indexed results equal scan results on fixtures including Unicode, long lines, ignored and renamed files.
- Property test for the candidate filter never dropping a true match.
- Stale index after external change.

## Measurable acceptance criteria

- Differential tests pass on every fixture.
- Quick Open on the large corpus entry answers from the index without walking the tree.
- The default-on or opt-in decision is recorded with numbers.

## Required documentation and ADR updates

- architecture/files-and-search.md and indexing.md.
- limitations.md.

## Known risks and limitations

- Trigram indexes are large for some repositories; the budget and opt-out must be real.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: performance, property-based-testing, rust-engineering.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-005 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(005): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: the files and recent-files categories of Search Everywhere (U5) and the Search tool window (U9).** Both use the index when it is ready and the scan otherwise, and say which.
