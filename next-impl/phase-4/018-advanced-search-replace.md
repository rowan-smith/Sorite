# P4-018 — Advanced search and coordinated replace

**Task identifier:** P4-018. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Complete workspace search: scopes, dependency search, previews, history and previewed multi-file replace.

## Relevant architectural context

Phase 4 spec 10. Scoped streaming search exists (ADR 0031); indexes from P4-005.

## Dependencies and prerequisites

P4-005, P4-007, P4-013.

## Existing implementation to inspect or reuse

Search service and panel; DiffView; refactoring engine.

## Functional requirements

- Scopes: file, selection, project, project and its dependencies, workspace, open editors, changed files, custom include and exclude sets saved by name.
- Search in dependency sources and attached or decompiled documents on request.
- Result previews with context, grouping and incremental updates as files change.
- Bounded search history per workspace, private.
- Replace with preview, per-match inclusion, regular-expression captures and case preservation, applied as one workspace transaction.

## Architectural and integration requirements

- One search entry point; scopes come from the project model.

## Performance and resource requirements

- Searching a project scope must not walk other projects.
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

- Structural and semantic search (P4-019).

## Required automated and manual tests

- Scope correctness on multi-root fixtures.
- Replace undo and conflict with external change.
- Large result sets and cancellation.

## Measurable acceptance criteria

- Replace across 1,000 files in the large corpus entry previews, applies and undoes as one step, with recorded timing.

## Required documentation and ADR updates

- architecture/files-and-search.md.
- guides.

## Known risks and limitations

- Dependency search can be very large; explicit and bounded.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: rust-engineering, end-to-end-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-018 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(018): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: the Search tool window (U9).** Scopes, history, previews and previewed multi-file replace complete the window delivered by NF-015.

## Amendment 2026-12-18: P4-001 reconciliation

Delivered in Phase 3 003 and 004: streaming workspace search with include and exclude scopes (ADR 0031) and replace as a reviewed multi-file proposal (`proposal_from_search`). The P4-001 corpus shows search results capped at 5,000 matches on the two largest entries; remaining here are the other scopes, dependency search, history, per-match inclusion and case preservation.
