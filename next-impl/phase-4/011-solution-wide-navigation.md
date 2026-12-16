# P4-011 — Solution-wide semantic navigation

**Task identifier:** P4-011. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P0.

## Objective

Make declaration, definition, implementation, type definition, usages and symbol search work across projects and roots, with exact and approximate results clearly separated.

## Relevant architectural context

Phase 4 spec 5. Phase 3 012 delivers these per server. Across projects, several servers or server instances may own parts of the answer.

## Dependencies and prerequisites

P4-006, P4-007, P4-010.

## Existing implementation to inspect or reuse

ide-core navigation and symbols; LSP routing by owner; Phase 3 012 implementation; fact model from P4-002.

## Functional requirements

- Fan-out of navigation and usage queries to every provider instance whose project can reference the symbol, decided from the project graph, with merge and de-duplication.
- Results grouped by project and by class (exact semantic, approximate, textual); read and write access shown where the provider reports it.
- Navigation history (back and forward) across documents, groups and virtual documents, persisted per workspace within a bound.
- Streaming results, cancellation and stale-revision rejection.
- Clear partial states when a provider is still loading or unavailable.

## Architectural and integration requirements

- One navigation service in the core; the frontend renders one result model.
- No provider is started only to answer a query unless the user's action needs it and the cost is shown.

## Performance and resource requirements

- Record navigation latency p50 and p95 on the corpus for warm providers.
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

- No hierarchies (P4-012).
- No refactoring.

## Required automated and manual tests

- Multi-project fixtures in each ecosystem with real providers.
- Two providers returning overlapping results.
- Stale and cancelled queries.
- Navigation history after file rename and deletion.

## Measurable acceptance criteria

- Find usages on a symbol used in three projects returns all usages grouped by project in each ecosystem fixture, or the gap is recorded in the matrices.
- No result is shown without its class.

## Required documentation and ADR updates

- architecture/languages.md.
- Compatibility matrices: navigation rows.

## Known risks and limitations

- Server instances per project multiply memory; coordinate with P4-010 unloading.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-011 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(011): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: usages and results as a bottom-dock tab; navigation as registered commands from the editor context menu and Search Everywhere (U8, U14).** Exact and approximate results are visually separate.

## Amendment 2026-12-16: workspace-wide symbol links from Phase 3 036

Moved here by the owner at the Phase 3 036 final approval. In 036, `Ide::ai_answer_links` (`ide_core::ai_links`) links a symbol named in an AI answer only when it matches the active document's outline at its current revision; nothing is asked of a language server and nothing is guessed. This package extends that resolution workspace-wide through the solution-wide symbol index (P4-006) and navigation built here: a name resolves to every matching declaration across open roots, ambiguous names are shown as a choice rather than a single guessed target, results carry the index revision and are rejected when stale, and roots whose AI sharing is off or files the outbound path policy refuses are never offered. Tests: ambiguous names, stale index, excluded root, bound on links per answer (`MAX_LINKS`).
