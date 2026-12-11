# P4-019 — Structural and semantic search and replace

**Task identifier:** P4-019. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Let users search by code structure and by meaning where a provider supports it.

## Relevant architectural context

Phase 4 spec 9 and 10. Tree-sitter trees exist for supported grammars; some providers offer structural search (for example rust-analyzer SSR).

## Dependencies and prerequisites

P4-018, P4-006.

## Existing implementation to inspect or reuse

Syntax module and queries; provider capabilities.

## Functional requirements

- Structural search over syntax trees with a pattern language using code-like templates with placeholders, per grammar, results labelled syntactic.
- Provider-backed semantic structural search and replace where advertised, labelled semantic.
- Structural replace through the reviewed transaction path.
- Semantic search in the sense of kind-filtered symbol queries (for example all implementations of an interface, all callers) surfaced as saved queries.
- Embedding-based natural-language search is assessed in writing only.

## Architectural and integration requirements

- Patterns compile to Tree-sitter queries or provider requests; no new parser.

## Performance and resource requirements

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

- No vector database or embedding index in this package.

## Required automated and manual tests

- Golden tests per grammar.
- Replace correctness and undo.
- Provider path with a real server.

## Measurable acceptance criteria

- A documented pattern set works on fixtures for each supported grammar.
- Every result shows whether it is syntactic or semantic.

## Required documentation and ADR updates

- guides for structural search.
- backlog entry for embedding search with the assessment.

## Known risks and limitations

- Pattern language scope creep; keep to placeholders and kinds.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, unit-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-019 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(019): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: a mode of the Search tool window (U9),** offered only where a provider supports it.
