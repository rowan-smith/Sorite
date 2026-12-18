# P4-002 — Semantic fact model: authoritative and approximate knowledge

**Task identifier:** P4-002. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P0.

## Objective

Define one contract for what Sorite knows about code, so that every consumer can tell a compiler-backed fact from a syntactic or textual approximation, and so that LSP is one source among several rather than the ceiling.

## Relevant architectural context

Phase 4 spec 3.3 and 5. Today semantic answers come live from language servers (ide-languages lsp, ADR 0004, 0015, 0017) and syntax from Tree-sitter. Indexing, navigation, refactoring, inspections, impact analysis and AI all need a shared vocabulary for symbols, locations, relations and their provenance.

## Dependencies and prerequisites

P4-001.

## Existing implementation to inspect or reuse

ide-languages provider contracts (provider/mod.rs), lsp client and capabilities, syntax module; ide-extensions contracts.rs; ide-core symbols.rs; ADR 0015, 0017, 0033.

## Functional requirements

- Types for symbol identity (stable across sessions where the provider gives one, otherwise scoped and marked unstable), location with document revision, relation kinds (declares, defines, references, implements, overrides, calls, imports, tests, generates) and fact provenance: source (provider id and version), confidence class (authoritative, derived, approximate, textual), revision and project generation.
- A capability tier per provider and per relation: none, live query only, indexable export, compiler-backed model.
- A provider extension point beyond LSP: an optional out-of-process analysis host protocol for providers that expose more than LSP (for example a Roslyn or JDT based host), versioned and negotiated like other contracts; this package defines the contract and a fake host only.
- Staleness rules: a fact is valid only for its revision and generations; consumers must be able to ask whether it is current.

## Architectural and integration requirements

- Lives beside the existing provider contracts; no new crate unless the ADR shows a cycle otherwise.
- No fact store here (P4-003).
- Existing LSP-backed features are mapped onto the model without behaviour change.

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

- No real analysis host for any language.
- No index.

## Required automated and manual tests

- Unit and property tests for identity, ordering and staleness.
- Fake provider at each tier.
- Contract digest and wire compatibility tests.

## Measurable acceptance criteria

- Every existing navigation result type can be expressed in the model with a confidence class.
- The fake analysis host round-trips each relation kind under cancellation and stale generations.

## Required documentation and ADR updates

- Proposed ADR: semantic fact model and provider tiers.
- docs/docs/architecture/languages.md and contracts.md.

## Known risks and limitations

- Over-abstraction; the model is limited to relations a delivered consumer needs in Phase 4.
- Stable symbol identity is not available from most language servers.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: architecture, language-intelligence, property-based-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-002 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(002): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: appearance and icon packs

Requested by the owner on 2026-12-11; ADR 0065 accepted with conditions the same day (/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md). Specification /docs/docs/architecture/appearance-packs.md; order of work /docs/docs/roadmap/appearance-packs.md#4-order-of-work-in-the-queues. Symbol facts publish `symbol.*` and modifier keys through the appearance classification contract (NF-R11), as registry minor versions where new kinds are needed.

## Amendment 2026-12-18: P4-001 reconciliation

Phase 3 012 already ties every language-server result to a document revision and drops stale ones (ADR 0041); this package adds the authority, provenance, confidence and freshness contract on top and migrates those results to it. The owner's 2026-12-18 brief makes the contract mandatory for every consumer (predictive debugging, change impact, architecture intelligence, refactoring, inspections, agentic AI) and requires the intelligence states ready, partial, stale and unavailable.
