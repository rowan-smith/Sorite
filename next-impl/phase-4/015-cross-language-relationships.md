# P4-015 — Cross-language relationships

**Task identifier:** P4-015. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Discover and navigate relationships that cross language boundaries, and automate changes only where the relationship is established reliably.

## Relevant architectural context

Phase 4 spec 6.3; a differentiation candidate (see differentiation.md). Examples: FFI and P/Invoke declarations, generated bindings, OpenAPI or protobuf contracts and their clients, configuration keys bound in code, build-system references.

## Dependencies and prerequisites

P4-006, P4-007, P4-011.

## Existing implementation to inspect or reuse

Supporting-file intelligence and schemas from Phase 3 013; dependency graph; fact model relation kinds.

## Functional requirements

- A relation provider contract for cross-language edges, each with a confidence class and its evidence.
- First providers, chosen for reliability: generated-binding links from generator metadata, contract files to generated code, build-system references to targets, and configuration keys to typed binding sites where the framework provider reports them.
- Navigation both ways and inclusion in usages, in a separate cross-language group.
- A written investigation of rename propagation across boundaries; automation is enabled only for relation kinds whose precision was measured on the corpus and found sufficient, otherwise results are shown as review suggestions.

## Architectural and integration requirements

- Edges are stored in the index with provenance.
- Heuristic matchers are opt-in and labelled.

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

- No database mappings (P4-029).
- No heuristic string matching presented as fact.

## Required automated and manual tests

- Fixtures per relation kind.
- Precision measurement on the corpus recorded per kind.

## Measurable acceptance criteria

- Each shipped relation kind has a measured precision and a stated threshold decision.
- No automated edit crosses a boundary without that evidence.

## Required documentation and ADR updates

- architecture/languages.md.
- differentiation.md outcome.

## Known risks and limitations

- Low precision makes the feature noisy; shipping fewer, reliable kinds is acceptable.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, architecture, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-015 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(015): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.
- **Review checkpoint: stop after this package.** Navigation and refactoring (011–015): data-safety of workspace transactions, provider coverage and honest capability reporting. Follow the checkpoint protocol in /next-impl/README.md and wait for the owner's approval before the next package.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: gutter and inline navigation affordances in the editor (U8).**

## Amendment 2026-12-16: semantic cross-language refactoring from Phase 3 036

Moved here by the owner at the Phase 3 036 final approval. The cross-language relationships built here are the source P4-014 uses for advanced semantic cross-language refactoring; 036 offers only basic multi-file reviewed proposals and does not infer such relationships. Every relationship used by a refactoring carries its evidence and confidence, and an uncertain relationship is shown for review, never applied silently.
