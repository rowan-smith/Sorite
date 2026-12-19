---
title: Phase 4E — First-party extensions
---

# Sorite — Phase 4E: first-party extensions

Status: planned. Requested by the owner on 2026-12-19; nothing on this page is implemented. Phase 4E runs between [Phase 4H](./phase-4h.md) and [Phase 5](./phase-5.md): it starts after the owner accepts Phase 4H (P4H-017), and Phase 5 starts after the owner accepts Phase 4E (P4E-900). The work queue is `/next-impl/phase-4e/`.

## Objective

Build focused, optional capabilities as **first-party extensions that Sorite ships itself**, rather than growing the core. Each extension appears in the Extensions view, can be enabled or disabled globally and per workspace, is configured through declared settings, and costs nothing measurable while disabled or unused.

The owner supplies extension ideas over time. Each idea becomes one package in the queue; the table below lists them as they arrive.

## Rules

- Extensions use only the approved platform: [ADR 0055](../adr/0055-extension-platform.md) and the Phase 3A contracts, format 5 metadata ([ADR 0070](../adr/0070-extension-metadata-classification-and-discovery.md)), bundled first-party extensions in the one registry ([ADR 0071](../adr/0071-first-party-functionality-as-bundled-extensions.md)), disable-is-dead and honest attribution ([ADR 0072](../adr/0072-extension-deactivation-enablement-and-resource-attribution.md)), decoration providers ([ADR 0073](../adr/0073-editor-decoration-providers-and-nesting-colour-roles.md)), declarative settings ([ADR 0074](../adr/0074-declarative-extension-settings.md)) and the source layout with its boundary test ([ADR 0078](../adr/0078-extension-source-layout.md)).
- **Bundled, compiled-in pattern only**, as `sorite.rainbow-brackets`, `sorite.rainbow-indents` and `sorite.ai` already do: a format 5 manifest and a Rust crate under `/extensions/<category>/<name>/`, statically linked, registered at the composition root, activated lazily.
- **No executable extension runtime** is chosen or depended on without the owner's separate approval after P4-036. A package that needs one is conditional and waits. Marketplace, signing, remote transport and external AI protocols stay separately gated.
- Views are native, on the unified UI components ([unified UI](./unified-ui.md)).
- A missing contract is recorded and proposed as the smallest change to the shared crate that owns it, never bypassed.
- Measurements against the Phase 4H baseline are advisory and never a CI gate.
- **Product documentation with real screenshots is a completion requirement**, as for every phase ([Phase-end product documentation](../development/product-documentation.md)).
- Owner-run and physical-hardware checks are deferred to FINAL-000 ([ADR 0098](../adr/0098-verification-policy-and-frontend-roles.md)).

## Packages

| Package | Extension | Owner idea | Status |
|---|---|---|---|
| P4E-001 | Baseline, contract gap review, conventions | Queue scaffolding | Planned |
| P4E-002 | Sorite Architecture (`sorite.architecture`): dependency graphs, architecture intelligence, boundary rules, metrics, export | 2026-12-19 | Planned; open decisions: overlap with P4-031, new category |
| P4E-003 | Sorite API Studio (`sorite.api`): REST, GraphQL, gRPC and WebSocket clients, collections, environments, response comparison, contract-test runs (OpenAPI moved to P4E-017, Generate API Request to P4E-016) | 2026-12-19 | Planned; open decisions: fold in the HTTP client, private-network HTTP |
| P4E-004 | Sorite Code Health (`sorite.code-health`): dashboard of unused code, complexity, duplication, coverage and hotspots from Git history | 2026-12-19 | Planned; open decisions: complexity and duplication sources |
| P4E-005 | Sorite Security (`sorite.security`): security and supply-chain analysis built on established scanners and the existing dependency audits | 2026-12-19 | Planned; open decisions: first areas, tool catalogue |
| P4E-006 | Sorite Dev Environments (`sorite.environments`): environments, `.env` and configuration hierarchies, comparison, missing variables, credential references, run configuration integration | 2026-12-19 | Planned; open decisions: shared model with API Studio |
| P4E-007 | Sorite Data Tools (`sorite.data-tools`): JSON, XML, YAML/TOML, CSV, JWT, encoding, data diff and fixture generation, all local | 2026-12-19 | Planned |
| P4E-008 | Sorite Documentation (`sorite.documentation`): previews, broken links, outdated API docs, doc-to-symbol navigation, ADRs, changelogs, coverage | 2026-12-19 | Planned; open decision: fold in the Markdown preview |
| P4E-009 | Sorite Regex playground (extends `sorite.regex`): real engines per language, live matches, captures, substitutions, explanations, backtracking limits | 2026-12-19 | Planned; open decision: first authoritative engines |
| P4E-010 | Sorite Migrations (`sorite.migrations`): impact, preview, review and verify migrations with ecosystem tools and transactional refactoring; no autonomous mass refactoring | 2026-12-19 | Planned; open decision: first ecosystems |
| P4E-011 | Sorite Observability (`sorite.observability`): structured logs, OpenTelemetry traces, correlation, stack traces, exception grouping, debugger and container integration | 2026-12-19 | Planned; open decision: local OTLP receiver |
| P4E-012 | Sorite Binary Explorer (`sorite.binary-explorer`): symbols, size attribution, disassembly navigation, build-to-build comparison | 2026-12-19 | Planned; open decision: confirm base scope |
| P4E-013 | Sorite Diagrams (`sorite.diagrams`): authored Mermaid, PlantUML, Graphviz, sequence, ER and C4 diagrams with live preview and export | 2026-12-19 | Planned; open decision: renderer routes |
| P4E-014 | Sorite Test Lab (`sorite.test-lab`): flaky tests, performance and coverage comparisons, dependencies, parameterised tests, mutation testing, impact | 2026-12-19 | Planned; open decision: first mutation tools |
| P4E-015 | Sorite EF Core (`sorite.dotnet.efcore`): discovery, Migration Manager, safe migration operations with SQL preview, model explorer, ER diagrams, schema comparison, scaffolding (checkpoint) | 2026-12-19 | Planned; database-connected parts need database tooling approval (P4-028/029) |
| P4E-016 | Sorite ASP.NET Core (`sorite.dotnet.aspnet`): endpoint discovery and explorer, request generation, framework intelligence, OpenAPI association, approved runtime discovery (checkpoint) | 2026-12-19 | Planned |
| P4E-017 | Sorite OpenAPI (`sorite.openapi`): OpenAPI 3.0 to 3.2 intelligence, API Explorer, request generation, contract comparison, framework provider interface, code generation, contract validation (checkpoint) | 2026-12-19 | Planned; open decisions: mock servers, generator catalogue |
| P4E-018 | Sorite Kubernetes (`sorite.kubernetes`): connections, resource explorer, manifest intelligence, logs, terminals, port forwarding, reviewed operations, Helm and Kustomize (checkpoint) | 2026-12-19 | Planned; remote cluster connections approved 2026-12-19 (below) |
| P4E-020 | Sorite Messaging (`sorite.messaging`): Broker and Zenoh exploration, safe inspection, reviewed publishing/query/replay, message-flow and source navigation (P1) | 2026-12-19 | Planned; proposed scope; see package for open decisions; proposed checkpoint |
| P4E-021 | Sorite CI/CD (`sorite.cicd`): Pipeline intelligence, run/job graphs, logs/artifacts, failure-to-source navigation and reviewed actions (P1) | 2026-12-19 | Planned; proposed scope; see package for open decisions; proposed checkpoint |
| P4E-022 | Sorite Localization (`sorite.localization`): Translation tables, locale/fallback comparison, placeholder validation, navigation and reviewed key refactoring (P2) | 2026-12-19 | Planned; proposed scope; see package for open decisions |
| P4E-023 | Sorite Query Profiler (`sorite.query-profiler`): Execution plans, operator metrics, comparisons, evidence-based tuning hints and optional ORM correlation (P2) | 2026-12-19 | Planned; proposed scope; see package for open decisions; proposed checkpoint |
| P4E-024 | Sorite Request Journey (`sorite.request-journey`): Evidence-aware static/observed request graphs, spans, database/message links and latency/source navigation (P2) | 2026-12-19 | Planned; proposed scope; see package for open decisions |
| P4E-025 | Sorite Protobuf (`sorite.protobuf`): Proto schema intelligence, descriptor navigation, compatibility and reviewed protoc/Buf code generation (P2) | 2026-12-19 | Planned; proposed scope; see package for open decisions |
| P4E-026 | Sorite Package Publisher (`sorite.package-publisher`): Package metadata, build/pack, artifact review and explicitly approved exact-artifact registry publication (P2) | 2026-12-19 | Planned; proposed scope; see package for open decisions; proposed checkpoint |
| P4E-900 | Phase 4E acceptance (checkpoint) | Queue scaffolding | Planned |

P4E-019 is reserved for the previously proposed Terraform package; not counted as a planned extension until its specification is recorded.

## Checkpoints

| After package | Reviewed |
|---|---|
| P4E-015 | EF Core extension after validation (owner request) |
| P4E-016 | ASP.NET Core extension after implementation (owner request) |
| P4E-017 | OpenAPI extension (owner request) |
| P4E-018 | Kubernetes extension (owner request) |
| P4E-020 | Messaging: proposed external effects/security/contract review (confirm at P4E-001) |
| P4E-021 | CI/CD: proposed external effects/security/contract review (confirm at P4E-001) |
| P4E-023 | Query Profiler: proposed external effects/security/contract review (confirm at P4E-001) |
| P4E-026 | Package Publisher: proposed external effects/security/contract review (confirm at P4E-001) |
| P4E-900 | Every extension against the exit criteria in `/next-impl/phase-4e/README.md`; end of Phase 4E |

The owner may add checkpoints as the queue grows; P4E-001 proposes them once the packages are known.

## Owner decisions

**2026-12-19: remote Kubernetes API connections (P4E-018).** The owner approved remote Kubernetes cluster connections through explicitly selected and authorised kubeconfig configurations, for local, remote, self-hosted and managed clusters. Connecting to a Kubernetes API is remote *service connectivity*, not remote *development*: it does not host a remote workspace, run remote language services or provide a general-purpose remote transport. Required: explicit connection approval and effective cluster identity verification; kubeconfig provenance validation and separate approval for credential plugins; TLS validation and RBAC enforcement; separate permissions for inspection, logs, terminals, port forwarding and mutations; extra safeguards for production and unclassified clusters; no automatic connections, credential execution or deployments; bounded watches, connection limits, cancellation and reclamation; reuse of Services and credential contracts; no agent-driven mutations. P4-039 is no longer a prerequisite for ordinary Kubernetes API connections; it still gates remote development, remote workspace hosting, SSH infrastructure and remote Docker connections. P4E-018 keeps its owner acceptance checkpoint.

## Open owner decisions

| Decision | Needed by |
|---|---|
| Default enablement of each extension where the package leaves it open | each package |
| Whether to run Phase 4E or go straight to Phase 5 if no extension ideas are queued when Phase 4H is accepted | P4H-017 |
