# P4-021 — Framework intelligence: Java and JavaScript or TypeScript

**Task identifier:** P4-021. **Phase:** Phase 4 — Deep language intelligence, indexing and differentiation. **Priority:** P1.

## Objective

Deliver framework modules for Spring and JPA, and for React, Angular, Vue and Node.

## Relevant architectural context

Phase 4 spec 8. Uses the contract from P4-020.

## Dependencies and prerequisites

P4-020, P4-009.

## Existing implementation to inspect or reuse

Java and JS/TS providers; available framework language servers and plugins (for example Spring tooling, Angular and Vue language services) with licences.

## Functional requirements

- Spring and Spring Boot: bean and injection relationships, request mappings, configuration properties.
- JPA and Hibernate: entity mappings, read-only.
- React: component relationships and props navigation from the TypeScript service.
- Angular and Vue: template intelligence through their language services where redistributable.
- Node: package scripts, entry points, framework routing for one representative server framework.

## Architectural and integration requirements

- Prefer existing framework language services as providers over bespoke engines.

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

- No full framework parity claims.

## Required automated and manual tests

- One real fixture per framework with stated versions.

## Measurable acceptance criteria

- Each framework has matrix rows with verified, partial or unsupported and evidence.

## Required documentation and ADR updates

- Compatibility matrices.

## Known risks and limitations

- Several framework services multiply memory; lazy and unloadable.

## Completion and validation requirements

- Read AGENTS.md, /.skills/README.md, the queue README in this directory, this file and the matching section of /docs/docs/roadmap/phase-4.md. Load only the skills named here: language-intelligence, integration-testing.
- Inspect the code named above before writing; names in this file are proposals unless marked existing. Reuse working functionality and do not repeat delivered work.
- Run the checks the queue README lists for every affected crate and for the WebView workbench when it is touched, plus the docs build. Report exact commands, tool versions, operating systems and real outcomes; disclose anything not run.
- Append a section for P4-021 to the ledger /docs/docs/roadmap/phase-4-validation.md: changed files, decisions, requirement-to-evidence trace, measurements with environment, limitations and unverified behaviour.
- Update the language compatibility matrices and known limitations where this package changes them. Commit as `phase4(021): …` and delete this file in the same commit. A blocked package keeps its file with a blocker note; stop dependent work.

## Amendment 2026-12-11: unified UI integration

Requested by the owner on 2026-12-11 (/docs/docs/roadmap/unified-ui.md; foundation queue /next-impl/unified-ui/). The rules for every package (unified-ui.md#rules) apply: build on the shared shell, tokens and components; one command path; register rather than hard-code; real state only; shared progress and error feedback; editor state preserved; record the unified-UI paragraph in this package's ledger entry. User-interface parts are built natively on the unified shell. **Place: contributions through the language module.** Framework views, node kinds, run-configuration types, inspections and settings pages (under Languages and frameworks, U16) register through the contribution mechanisms; no framework-specific control or label in the shared shell (U15, U18).

## Amendment 2026-12-11: appearance and icon packs

Requested by the owner on 2026-12-11; ADR 0065 accepted with conditions the same day (/docs/docs/adr/0065-appearance-packs-and-semantic-icons.md). Specification /docs/docs/architecture/appearance-packs.md; order of work /docs/docs/roadmap/appearance-packs.md#4-order-of-work-in-the-queues. Framework modules publish `framework.*` keys and code roles as in P4-020's amendment, from facts they already compute.

## Amendment (2026-12-16): language extensions and inspectors

Source: [Language extensions and engineering inspectors](../../docs/docs/roadmap/language-extensions-inspectors.md) (readiness audit, owner request 2026-12-16).

- Equivalent inspectors in the Java and JavaScript/TypeScript framework modules: Java streams pipelines, Spring beans (dependency injection), JPA entities (ORM), JavaScript promise and async chains, serialization contracts (Jackson, class-transformer and similar), endpoint discovery (Spring MVC, Express-like routers) linked to OpenAPI. Same certainty labels and source separation as P4-020.

## Amendment (2026-12-22): carried from P4-020

The framework module contract is delivered (ADR 0109, proposed; `ide_language_api::frameworks`, provider contract 3.20). Build Java and JavaScript modules on it; the core host and the Frameworks window need no change. Carried from P4-020 for all languages: framework completion sources, run-configuration types, configuration-key relations, and `framework.*`/`role.*` classification keys (ADR 0065) once a lazy classification path exists.
