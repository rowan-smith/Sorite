# P4-012 — Hierarchies and related-symbol navigation

**Task identifier:** P4-012. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Add type, call and inheritance hierarchies, source-to-test navigation, and navigation into dependencies, generated and decompiled sources.

## Relevant architectural context

Phase 4 spec 5. Phase 3 012 negotiates call and type hierarchy per server; 021–025 provide virtual documents for artifacts.

## Dependencies and prerequisites

P4-011; Phase 3 021–026.

## Existing implementation to inspect or reuse

Phase 3 012 hierarchy code; artifact virtual documents; test explorer model.

## Functional requirements

- Type hierarchy, inheritance, interface implementations and overrides; incoming and outgoing calls, expandable lazily.
- Source and test navigation both ways from the test index and naming conventions, labelled approximate where it is convention-based.
- Navigation into external dependency sources, attached sources and decompiled documents, read-only, with provenance.
- Navigation into generated sources with a marker and a link to the generator input where known.
- Related symbols: declarations, overloads, partial definitions and usages summary.

## Architectural and integration requirements

- Hierarchies are provider-backed; Sorite does not infer inheritance by text.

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

- No visual graph (P4-031).

## Required automated and manual tests

- Real providers per ecosystem for each hierarchy they advertise.
- Unsupported capability paths.
- Decompiled and generated navigation fixtures.

## Measurable acceptance criteria

- Each hierarchy works for every provider that advertises it, and the matrices record those that do not.

## Required documentation and ADR updates

- Compatibility matrices.
- guides for navigation.

## Known risks and limitations

- Provider coverage is uneven; gaps are documented, not papered over.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-012 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(012): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: hierarchies as a registered right tool window with contextual visibility (U11).**

## Amendment 2026-12-18: P4-001 reconciliation

Delivered in Phase 3 012: call and type hierarchies and implementations as location lists, per server capability. Delivered in 021 to 025: read-only virtual documents for decompiled and generated artifacts. Remaining here: inheritance and override navigation as trees, source and test navigation, dependency and attached sources, generated-source markers, related symbols.
