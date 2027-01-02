# P4E-017 — Sorite OpenAPI (`sorite.openapi`)

> **State, 2027-01-02:** sections 1 to 5, 8 and 9 and the checks of section 7 are built (ledger `#p4e-017`). The package stops for the owner's acceptance. Left, each behind a decision: code generation (section 6), files of test examples and mock servers (section 7), hover for references, and comparison with the description of a running program.

**Task identifier:** P4E-017. **Phase:** Phase 4E — First-party extensions. **Priority:** P1. **Owner idea:** "Sorite OpenAPI — Extension Specification", supplied by the owner on 2026-12-19 03:42 UTC in the thread "Plan first-party extensions phase". The requirements below are the owner's specification, condensed without dropping any item; wording marked *Proposed* is the planner's.

## Objective

Integrated OpenAPI authoring, validation, documentation, comparison and generation workflows: **language-independent API contract intelligence**.

## Extension identity

- Id: `sorite.openapi`. Display name: Sorite OpenAPI. Category (ADR 0070): *Proposed* the same API category as `sorite.api`. Directory (ADR 0078): `/extensions/api/openapi/` (*Proposed*).
- Distribution: bundled first-party extension. Default enablement: *Proposed* enabled. Workspace enablement: yes.
- Activation: lazy, on OpenAPI document discovery or explicit use.

## Ownership across the API packages (owner decision 2026-12-19, by this specification)

- **`sorite.openapi` owns** OpenAPI document intelligence, the API Explorer and interactive documentation, contract comparison, code generation, schema-aware request and response validation, contract test fixtures, optional mock servers, and the **shared API contract provider interface** (host contract).
- **API Studio (P4E-003)** keeps protocols, collections, environments, sending and history, and consumes OpenAPI validation through the contract provider and host contracts.
- **Framework extensions** (ASP.NET Core P4E-016, and later others) contribute endpoint and schema metadata through the provider interface.
- **Documentation (P4E-008)** delegates OpenAPI previews here.
- No extension depends on another (ADR 0078): the provider interface and validation entry points are host contracts in a shared crate, owned by the core owner and reviewed at this package.

## Relevant architectural context (reuse, never duplicate)

- Shared JSON and YAML schema engine and registry, with standalone OpenAPI 3.0 validation from P4-023 (3.1 needs `$dynamicRef` support there; 3.2 likewise to assess). Formatting through existing document services.
- HTTP client (ADR 0089) and environments for request generation and execution.
- P4-030 plans OpenAPI and protobuf diff tools for public contract change detection; P4-015 plans OpenAPI contracts as cross-language relationships. Contract comparison here reuses whichever of those lands, and either supplies the other.
- Preview host (NF-021, ADR 0084), diff view, reviewed-change infrastructure, process supervision, toolchain service.

## Owner requirements

### 1. Document intelligence

OpenAPI JSON and YAML, version-aware: schema validation; completion; hover documentation; reference resolution; navigation between schemas and operations; rename refactoring where references resolve reliably; diagnostics for invalid and unresolved references; formatting through existing document services. **OpenAPI 3.0, 3.1 and 3.2** according to published compatibility matrices. Swagger 2.0 conversion may be provided through supported external tooling.

### 2. API Explorer

Interactive documentation: paths and operations; parameters; request and response schemas; authentication schemes; response examples; reusable components; servers and tags; callbacks and webhooks where supported. Navigation between documentation and source definitions.

### 3. Request generation

Editable HTTP requests from selected operations: server selection, parameter substitution, request examples, authentication configuration. **Reuse the existing HTTP client.** Never execute requests automatically or forward credentials to unapproved destinations.

### 4. Contract comparison

Between workspace files, Git revisions, generated API documents and approved runtime API descriptions: added, removed and modified operations, parameters, response schemas and authentication requirements. Classify potentially breaking changes with evidence and confidence. **Compatibility analysis is never presented as exhaustive.**

### 5. Framework integration

Define a **shared API contract provider interface**; ASP.NET Core and other frameworks contribute endpoint and schema metadata. Bidirectional navigation between operations and implementation symbols where mappings can be established. Report contract and implementation discrepancies (including undocumented endpoints and unimplemented operations) **without duplicating framework intelligence**.

### 6. Code generation

Approved OpenAPI generators for API clients, server scaffolding, data transfer models and supported documentation formats (*Proposed* candidates to review: NSwag and Kiota for .NET, OpenAPI Generator (Java runtime), openapi-typescript, progenitor for Rust, datamodel-code-generator for Python). Expose generator versions, options and output destinations. **Preview generated changes before writing.** Process supervision and reviewed-change infrastructure.

### 7. Contract testing and mocking

Schema-aware request and response validation integrated with the HTTP client and testing services; explicit generation of contract test fixtures. **Optional** local mock servers as supervised, **loopback-bound** processes, **only after owner approval** (separate decision; not in the first delivery unless approved).

### 8. Workbench integration

OpenAPI Explorer; interactive documentation tabs; split source and preview views; contract comparison tabs; schema navigation; contextual request and generation commands; Problems integration.

### 9. Security and resource management

Local references resolved only within approved roots. Remote reference resolution needs explicit network permission and bounded retrieval. Protection against recursive references, oversized documents, unsafe YAML constructs (anchors and alias bombs, custom tags) and malicious generated content. **No automatic download or execution of generators.** Bounded document caches and lazy previews. Disabling releases resources without affecting existing HTTP or framework tooling.

## Implementation sequence (*Proposed*)

1. API contract provider interface and validation entry points (host contracts), reviewed with P4E-003 and P4E-016 owners.
2. Document intelligence for 3.0, then 3.1 and 3.2 as the schema engine allows; compatibility matrix.
3. API Explorer and split preview.
4. Request generation into the HTTP client.
5. Framework integration and discrepancies.
6. Contract comparison.
7. Code generation with previews.
8. Contract validation and fixtures; mock servers only if approved.
9. Validation.

## Dependencies and prerequisites

P4E-001; P4-023 schema engine; Phase 3 HTTP client and environments; P4-016 inspections; P4-030 and P4-015 where they land. **Packages P4E-003 and P4E-016 build on this package's provider interface**, so P4E-001 schedules P4E-017 before them (or at least its slice 1).

## Required automated and manual tests (owner)

Supported specification versions, recursive schemas, unresolved references, multi-file documents, breaking changes, generation previews, credential handling and malicious documents (billion-laughs YAML, deep recursion, huge files, remote-reference attempts without permission). Plus disable-is-dead with HTTP and framework tooling unaffected. Record compatibility, performance and accessibility evidence.

## Measurable acceptance criteria

- Compatibility matrix for 3.0, 3.1, 3.2 (and Swagger 2.0 conversion if provided) published with evidence.
- Breaking-change classification on the fixture set matches expectations, each with evidence and confidence.
- No generator runs or downloads, and no request is sent, without an explicit action.

## Required documentation and ADR updates

- Product guide "OpenAPI" with real screenshots, light and dark.
- Proposed ADR (next free number) for the shared API contract provider interface.
- Ledger entry; row on /docs/docs/roadmap/phase-4e.md.

**Stop for owner acceptance** (owner).

## Exclusions (owner)

Separate HTTP execution engine; automatic deployment; automatic API requests; unreviewed source generation; unrestricted remote schema fetching.

## Open owner decisions

- Mock servers (loopback, supervised): approve for the first delivery or later.
- Which generators are in the reviewed catalogue.

## Integration amendment — Service Mocking and JSON Schema Studio (2026-12-19)

Owner selected Service Mocking (P4E-064) and JSON Schema Studio (P4E-059) and requested consolidation. *Proposed ownership amendment:* P4E-017 retains API contract interface, OpenAPI validation, contract tests and fixture generation; 064 owns the sole supervised local mock runtime, declarative mock scenarios and lifecycle, consuming 017 contract data via host. Earlier optional mock-server work in this package is fulfilled through that integration, not a separate listener. Existing explicit owner approval before live mock execution remains required; this selection authorises planning only. 059 provides general JSON Schema authoring UI on the shared schema engine; 017 remains OpenAPI dialect owner. No hard dependency from 017 to later packages; offline contract slices may finish before 064/059. Review ownership at P4E-001.
