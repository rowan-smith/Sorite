# P4-014 — Refactoring operations by provider capability

**Task identifier:** P4-014. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P0.

## Objective

Deliver the refactoring catalogue through providers, each operation offered only where a provider can perform it semantically.

## Relevant architectural context

Phase 4 spec 6.1. Phase 3 012 delivers provider-backed rename, extract and change signature where servers offer them. Many operations are not in LSP; they come as code actions, server commands, or need an analysis host.

## Dependencies and prerequisites

P4-013; P4-002 analysis-host contract.

## Existing implementation to inspect or reuse

Phase 3 012 refactor code; server command allowlist; file-operation support in the LSP client.

## Functional requirements

- Rename for symbols, types, files, folders, namespaces and packages with reference updates.
- Move types, files, namespaces and packages.
- Extract variable, constant, method or function, interface, class or type; introduce parameter; inline variable and method; change signature; safe delete; organise imports; language construct conversions the provider offers.
- A capability table per provider and operation drives availability and disabled-state explanations.
- Where a mature provider offers more through an analysis host (for example Roslyn or JDT based), integrate that host for the operations LSP cannot express, one ecosystem first as the vertical slice chosen from the corpus evidence.

## Architectural and integration requirements

- All results go through P4-013.
- Server commands remain allowlisted per provider and version.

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

- No Sorite-written language analysers for refactoring.
- No cross-language automation (P4-015).

## Required automated and manual tests

- Real-provider tests per operation and ecosystem on fixtures with known expected output.
- Unicode identifiers, conflicts, stale revisions.
- Unsupported operations are not requested.

## Measurable acceptance criteria

- The matrices list every operation per language as verified, partial or unsupported with evidence.
- Rename of a public symbol across three projects passes in every ecosystem that supports it.

## Required documentation and ADR updates

- Compatibility matrices: refactoring rows.
- guides for refactoring.

## Known risks and limitations

- Analysis hosts carry heavy runtimes and licences; evaluated in the ADR before adoption.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, integration-testing, security.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-014 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(014): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: a Refactor group in the editor and project-tree context menus, from registered commands (U19).** An operation appears only where a provider can perform it.

## Amendment 2026-12-16: advanced semantic cross-language refactoring from Phase 3 036

Moved here by the owner at the Phase 3 036 final approval. 036 delivers only basic cross-language edits: an AI plan becomes one multi-file reviewed proposal across roots (`WorkspaceScope.roots`, root labels resolved by the core), with the normal preview, atomic apply and undo; no semantic understanding of the link between languages is claimed. Advanced semantic cross-language refactoring (renames and signature changes that follow relationships between languages, such as generated bindings, interop declarations, configuration keys and API contracts) is delivered here on the P4-013 transaction engine and the P4-015 relationship model, and AI-proposed refactorings use these operations rather than a second refactoring engine.
